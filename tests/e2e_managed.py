#!/usr/bin/env python3
"""Managed-aria2 and notification test. Needs aria2c and an EMPTY database in DATABASE_URL.
Usage: tests/e2e_managed.py path/to/ariadeck"""
import hashlib, http.cookiejar, http.server, json, os, re, socket, subprocess, sys, tempfile, threading, time, urllib.error, urllib.request

hooks, gntp = [], []

class Hook(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        hooks.append((self.path, self.rfile.read(int(self.headers["content-length"]))))
        self.send_response(200); self.end_headers()
    def log_message(self, *a): pass

def growl(sock):
    while True:
        c, _ = sock.accept(); c.settimeout(1); data = b""
        try:
            while True:
                chunk = c.recv(65536)
                if not chunk: break
                data += chunk
        except socket.timeout:
            pass_ = None
        gntp.append(data); c.sendall(b"GNTP/1.0 -OK NONE\r\n\r\n"); c.close()

srv = http.server.ThreadingHTTPServer(("127.0.0.1", 18412), Hook)
threading.Thread(target=srv.serve_forever, daemon=True).start()
gs = socket.socket(); gs.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1); gs.bind(("127.0.0.1", 18413)); gs.listen()
threading.Thread(target=growl, args=(gs,), daemon=True).start()

tmp = tempfile.mkdtemp()
env = dict(os.environ, ARIADECK_BIND="127.0.0.1:18410", ADMIN_PASSWORD="testpass123", ARIA2_MANAGED="true",
           ARIADECK_DATA=tmp + "/data", ARIA2_RPC_URL="http://127.0.0.1:18411/jsonrpc", ARIA2_RPC_SECRET="s3cret")
app = subprocess.Popen([sys.argv[1]], env=env, stdout=subprocess.DEVNULL)
opener = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(http.cookiejar.CookieJar()))

def api(method, path, body=None):
    req = urllib.request.Request("http://127.0.0.1:18410/api" + path, method=method,
        data=None if body is None else json.dumps(body).encode(), headers={"X-AriaDeck": "1", "Content-Type": "application/json"})
    try:
        return 200, json.load(opener.open(req, timeout=30))
    except urllib.error.HTTPError as e:
        return e.code, json.load(e)

def rpc(method, *params):
    body = {"jsonrpc": "2.0", "id": 1, "method": "aria2." + method, "params": ["token:s3cret", *params]}
    return json.load(urllib.request.urlopen("http://127.0.0.1:18411/jsonrpc", json.dumps(body).encode(), timeout=5))["result"]

def check(cond, label, info=""):
    print(("ok: " if cond else "FAIL: ") + label, "" if cond else info, flush=True)
    if not cond: raise SystemExit(1)

try:
    for _ in range(60):
        try:
            rpc("getVersion"); api("POST", "/login", {"username": "admin", "password": "testpass123"}); break
        except Exception:
            time.sleep(0.5)
    check(rpc("getGlobalOption")["max-concurrent-downloads"] == "1", "managed aria2 started with queue of 1")
    _, s = api("GET", "/settings")

    # Values typed in the form are tested without saving them first.
    s["ntfy"]["url"] = "127.0.0.1:18412/androcall"
    code, r = api("POST", "/notifications/test/ntfy", s)
    check(code == 200 and hooks and hooks[-1][0] == "/androcall", "unsaved ntfy URL without scheme works", r)
    code, r = api("POST", "/notifications/test/email", s)
    check(code != 200 and "username is empty" in r["error"], "empty email field is named", r)
    s["email"].update(username="admin", password="x", to="a@b.co")
    code, r = api("POST", "/notifications/test/email", s)
    check("sender 'admin' is not an email address" in r["error"], "bad sender is shown", r)

    s["gntp"].update(enabled=True, host="127.0.0.1", port=18413)
    code, r = api("POST", "/notifications/test/gntp", s)
    check(code == 200 and len(gntp) == 2, "GNTP register + notify", r)
    for packet in gntp:
        blocks = re.findall(rb"Identifier: (\w+)\r\nLength: (\d+)\r\n\r\n", packet)
        check(blocks and b"-Icon: x-growl-resource://" in packet, "GNTP packet carries binary icons")
        for ident, length in blocks:
            start = packet.index(b"Identifier: " + ident) ; start = packet.index(b"\r\n\r\n", start) + 4
            data = packet[start:start + int(length)]
            check(data.startswith(b"\x89PNG") and hashlib.sha256(data).hexdigest()[:32].encode() == ident, "icon resource intact") if ident == blocks[0][0] else None

    # Startup-only option: needs a restart, and the queue must survive it.
    code, r = api("POST", "/downloads", {"uris": ["http://10.255.255.1/a.bin"], "options": {"pause": "true"}})
    gid = r["gids"][0]
    code, o = api("GET", "/aria2/options")
    check(len(o["options"]) > 190 and o["managed"], "option catalogue served")
    values = {x["name"]: x["value"] for x in o["options"] if x["value"] is not None}
    values.update({"disk-cache": "32M", "user-agent": "AriaDeckTest"})
    code, r = api("PUT", "/aria2/options", {"options": values})
    check(code == 200 and r["warning"] is None, "options saved", r)
    now = rpc("getGlobalOption")
    check(now["disk-cache"] == str(32 * 1024 * 1024) and now["user-agent"] == "AriaDeckTest", "startup and live options applied")
    check(rpc("tellStatus", gid)["status"] == "paused", "download survived the restart")

    code, r = api("PUT", "/aria2/options", {"options": dict(values, **{"disk-cache": "lots"})})
    check(code == 400 and "not applied" in r["error"], "invalid value is rejected with aria2's reason", r)
    check(rpc("getGlobalOption")["disk-cache"] == str(32 * 1024 * 1024), "previous configuration restored")
    code, r = api("PUT", "/aria2/options", {"options": dict(values, **{"on-download-complete": "/bin/true"})})
    check(code == 400, "hook options need opt-in", r)
    print("ALL PASSED")
finally:
    app.terminate(); app.wait(20)
    left = subprocess.run(["pgrep", "-af", tmp + "/data/aria2.conf"], capture_output=True, text=True).stdout
    check(not left, "aria2 stopped with AriaDeck", left)
