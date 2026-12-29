#!/usr/bin/env python3
"""CLI and TUI test against a real server, aria2c and PostgreSQL (EMPTY database in DATABASE_URL).
Usage: tests/e2e_cli.py path/to/ariadeck path/to/ariadeck-cli
The TUI part needs Unix and `pip install pyte`."""
import fcntl, os, pty, select, struct, subprocess, sys, tempfile, termios, time
import pyte

server, cli = map(os.path.abspath, sys.argv[1:3])
tmp = tempfile.mkdtemp()
os.mkdir(tmp + "/www"); os.mkdir(tmp + "/dl")
open(tmp + "/www/big.bin", "wb").write(os.urandom(20_000_000))
env = dict(os.environ, ARIADECK_BIND="127.0.0.1:18610", ADMIN_PASSWORD="testpass123", ARIA2_MANAGED="true",
           ARIADECK_DATA=tmp + "/data", ARIA2_RPC_URL="http://127.0.0.1:18611/jsonrpc",
           ARIADECK_URL="http://127.0.0.1:18610", ARIADECK_CLI_CONFIG=tmp + "/cli.json", ARIADECK_PASSWORD="testpass123")
web = subprocess.Popen([sys.executable, "-m", "http.server", "18612", "--bind", "127.0.0.1", "-d", tmp + "/www"],
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
app = subprocess.Popen([server], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

def check(cond, label, info=""):
    print(("ok: " if cond else "FAIL: ") + label, "" if cond else info, flush=True)
    if not cond: raise SystemExit(1)

def run(*args, ok=True):
    r = subprocess.run([cli, *args], env=env, capture_output=True, text=True, timeout=30, stdin=subprocess.DEVNULL)
    if ok: check(r.returncode == 0, "cli " + " ".join(args[:2]), r.stderr)
    return r.stdout + r.stderr

try:
    for _ in range(60):
        if subprocess.run([cli, "login"], env=env, capture_output=True).returncode == 0: break
        time.sleep(0.5)
    run("options", "set", "dir=" + tmp + "/dl", "max-concurrent-downloads=1")
    url = "http://127.0.0.1:18612/big.bin"
    gid = run("add", url, "--limit", "1M").split()[1]
    run("add", url, "--out", "second.bin")
    time.sleep(3)
    listing = run("list")
    check("active" in listing and "waiting" in listing, "queue of one", listing)
    run("pause", gid[:8]); time.sleep(1)
    check("paused" in run("list"), "pause by prefix")
    run("resume", gid); time.sleep(3)
    info = run("info", gid)
    check("big.bin" in info and "─" in info, "info with graph", info)
    run("schedule", "add", url, "--name", "later", "--at", "2099-01-01 10:00", "--repeat", "daily")
    check("later" in run("schedule", "list"), "schedule listed")
    run("settings", "set", "ntfy.url", "127.0.0.1:1/x")
    check("http://127.0.0.1:1/x" in run("settings", "show"), "setting changed")
    check("unknown setting" in run("settings", "set", "nope.x", "1", ok=False), "unknown setting refused")
    check("split" in run("options", "list", "split"), "option list")

    # Drive the TUI in a real pseudo-terminal and read the screen.
    screen = pyte.Screen(130, 40); stream = pyte.ByteStream(screen)
    pid, fd = pty.fork()
    if pid == 0:
        os.execve(cli, [cli], dict(env, TERM="xterm-256color"))
    fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", 40, 130, 0, 0))
    def pump(seconds):
        end = time.time() + seconds
        while time.time() < end:
            if select.select([fd], [], [], 0.1)[0]:
                try: stream.feed(os.read(fd, 65536))
                except OSError: return
    def text(): return "\n".join(screen.display)
    def press(keys, wait=1.0): os.write(fd, keys.encode()); pump(wait)
    def expect(word, label):
        check(word in text(), "tui " + label, "\n" + text())
    pump(4); expect("big.bin", "queue"); expect("aria2 connected", "status"); expect("cumulus13@gmail.com", "footer")
    open(tmp + "/downloads.txt", "w").write(text())
    press("\r", 3); expect("Peak", "details graph"); open(tmp + "/detail.txt", "w").write(text()); press("\x1b")
    press(" ", 2.5); expect("paused", "space pauses"); press(" ", 2.5)
    press("a"); expect("Add downloads", "add form"); press(url + "\t\t\ttui.bin\r", 2.5); expect("tui.bin" if "tui.bin" in text() else "added to queue", "add")
    press("x"); expect("Files are kept", "remove asks"); press("n")
    press("2", 2); expect("History, page 1", "history")
    press("3", 2); expect("later", "schedules")
    press("4", 2); press("/"); press("max-concurrent\r", 1.5); expect("max-concurrent-downloads", "option search")
    press("\r"); expect("Set aria2 option", "option form"); press("\x152\r", 2.5)
    check(["max-concurrent-downloads", "2"] in [l.split() for l in run("options", "list", "max-concurrent").splitlines()], "option saved from tui")
    press("5", 2); expect("telegram.bot_token", "settings"); press("T", 1); press("?", 1); expect("switch page", "help"); press("\x1b")
    press("q", 1)
    check(os.waitpid(pid, 0)[1] == 0, "tui exits cleanly")
    for name in ("downloads", "detail"):
        print(open(f"{tmp}/{name}.txt").read())
    run("logout")
    check("not signed in" in run("history", ok=False), "logout ends the session")
    print("ALL PASSED")
finally:
    app.terminate(); web.terminate(); app.wait(20)
