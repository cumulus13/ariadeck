#!/usr/bin/env python3
"""Several aria2 servers and awkward links. EMPTY database in DATABASE_URL.
Usage: tests/e2e_multi.py path/to/ariadeck path/to/ariadeck-cli   (TUI part needs `pip install pyte`)"""
import fcntl, http.server, os, pty, select, struct, subprocess, sys, tempfile, termios, threading, time
import pyte

server, cli = map(os.path.abspath, sys.argv[1:3])
tmp = tempfile.mkdtemp()
for d in ("one", "two"): os.mkdir(f"{tmp}/{d}")
seen = []

class Files(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        seen.append(self.path)
        self.send_response(200); self.send_header("Content-Length", "5"); self.end_headers(); self.wfile.write(b"hello")
    def log_message(self, *a): pass

web = http.server.ThreadingHTTPServer(("127.0.0.1", 18712), Files)
threading.Thread(target=web.serve_forever, daemon=True).start()
aria = [subprocess.Popen(["aria2c", "--enable-rpc", f"--rpc-listen-port={p}", f"--rpc-secret={s}", f"--dir={tmp}/{d}", "--quiet"])
        for p, s, d in ((18713, "s1", "one"), (18714, "s2", "two"))]
env = dict(os.environ, ARIADECK_BIND="127.0.0.1:18710", ADMIN_PASSWORD="testpass123",
           ARIA2_RPC_URL="http://127.0.0.1:18713/jsonrpc", ARIA2_RPC_SECRET="s1",
           ARIADECK_URL="http://127.0.0.1:18710", ARIADECK_CLI_CONFIG=tmp + "/cli.json", ARIADECK_PASSWORD="testpass123")
app = subprocess.Popen([server], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

def check(cond, label, info=""):
    print(("ok: " if cond else "FAIL: ") + label, "" if cond else info, flush=True)
    if not cond: raise SystemExit(1)

def run(*args, ok=True):
    r = subprocess.run([cli, *args], env=env, capture_output=True, text=True, timeout=30, stdin=subprocess.DEVNULL)
    if ok: check(r.returncode == 0, "cli " + " ".join(args[:3]), r.stderr)
    return r.stdout + r.stderr

def wait(cond, label):
    for _ in range(40):
        if cond(): return check(True, label)
        time.sleep(0.5)
    check(False, label)

BASE = "http://127.0.0.1:18712/ff_get/87348/6054131457/"
NAME = "Make It Japanese -  Simple Recipes for Everyone  A Cookbook.pdf"
LINK = BASE + NAME + "?st=nL7rkjwYEFqtBesXEsrprg&e=1798747483"
try:
    for _ in range(60):
        if subprocess.run([cli, "login"], env=env, capture_output=True).returncode == 0: break
        time.sleep(0.5)
    run("servers", "add", "nas", "127.0.0.1:18714/jsonrpc", "--secret", "s2")
    check("nas" in run("servers", "list"), "server listed")
    time.sleep(3)

    screen = pyte.Screen(150, 40); stream = pyte.ByteStream(screen)
    pid, fd = pty.fork()
    if pid == 0:
        os.execve(cli, [cli], dict(env, TERM="xterm-256color"))
    fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", 40, 150, 0, 0))
    def pump(seconds):
        end = time.time() + seconds
        while time.time() < end:
            if select.select([fd], [], [], 0.1)[0]:
                try: stream.feed(os.read(fd, 65536))
                except OSError: return
    def text(): return "\n".join(screen.display)
    def press(keys, wait_=1.0): os.write(fd, keys.encode()); pump(wait_)

    # The reported link, pasted into the TUI add form (bracketed paste).
    pump(3); press("a"); press("\x1b[200~" + LINK + "\x1b[201~"); press("\r", 4)
    wait(lambda: os.path.exists(f"{tmp}/one/{NAME}"), "TUI: pasted link with spaces downloaded under its real name")
    check(sorted(os.listdir(f"{tmp}/one")) == [NAME], "exactly one download, not one per word", os.listdir(f"{tmp}/one"))
    check(any("st=nL7rkjwYEFqtBesXEsrprg&e=1798747483" in p and "%20%20Simple" in p for p in seen), "query and double spaces kept", seen)

    # Switch server with the picker and add there.
    press("s"); check("aria2 server" in text() and "nas" in text(), "TUI server picker", text())
    press("j"); press("\r", 3); check("nas (s: change)" in text(), "TUI switched server", text())
    check("Make It Japanese" not in text(), "queue is per server", text())
    press("a"); press(BASE + "second file (2).bin", 2); press("\r", 4)
    wait(lambda: os.path.exists(f"{tmp}/two/second file (2).bin"), "typed link downloaded by the second server")
    press("q"); check(os.waitpid(pid, 0)[1] == 0, "tui exits")

    run("--server", "nas", "add", "  <" + BASE + "third [3].bin>  ")
    wait(lambda: os.path.exists(f"{tmp}/two/third [3].bin"), "CLI --server with wrapped link")
    time.sleep(3)
    one, two = run("history"), run("--server", "nas", "history")
    check("Cookbook" in one and "second file" not in one, "history of default", one)
    check("second file" in two and "Cookbook" not in two, "history of nas", two)
    check("no server" in run("--server", "nope", "list", ok=False), "unknown server refused")
    run("servers", "rm", "nas")
    check("nas" not in run("servers", "list"), "server removed")

    # Web UI dropdown, when playwright is available.
    try:
        from playwright.sync_api import sync_playwright
    except ImportError:
        sync_playwright = None
    if sync_playwright:
        run("servers", "add", "nas", "127.0.0.1:18714/jsonrpc", "--secret", "s2"); time.sleep(3)
        with sync_playwright() as p:
            g = p.chromium.launch().new_page(viewport={"width": 1100, "height": 760}); g.set_default_timeout(8000); errors = []
            g.on("pageerror", lambda e: errors.append(str(e)))
            g.goto("http://127.0.0.1:18710"); g.fill("input[autocomplete=username]", "admin")
            g.fill("input[type=password]", "testpass123"); g.click("form button")
            g.wait_for_selector("#server:visible"); time.sleep(2)
            check("Cookbook" in g.inner_text("main"), "web: default server queue")
            g.select_option("#server", label="nas"); time.sleep(2)
            check("Cookbook" not in g.inner_text("main"), "web: dropdown switches queue")
            g.click("text=Add downloads"); g.fill("dialog textarea", BASE + "from web  ui.bin"); g.click("text=Add to queue")
            wait(lambda: os.path.exists(f"{tmp}/two/from web  ui.bin"), "web: added to the selected server")
            time.sleep(2); g.screenshot(path="/tmp/multi.png")
            for page in ("History", "Schedule", "aria2 options", "Settings"):
                g.click(f"nav >> text={page}"); time.sleep(1.5)
            check(not errors, "web: no script errors", errors)
    print("ALL PASSED")
finally:
    app.terminate()
    for a in aria: a.terminate()
    app.wait(20)
