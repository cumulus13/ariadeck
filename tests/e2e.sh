#!/bin/sh
# End-to-end test against a real aria2c and PostgreSQL.
# Usage: DATABASE_URL=postgres://... tests/e2e.sh path/to/ariadeck   (needs an EMPTY database)
set -eu
BIN=$1
TMP=$(mktemp -d)
B=http://127.0.0.1:18210
H='X-AriaDeck: 1'
cleanup() { kill $(jobs -p) 2>/dev/null || true; kill "${APP:-}" "${ARIA:-}" "${WEB:-}" "${HOOK:-}" 2>/dev/null || true; rm -rf "$TMP"; }
trap cleanup EXIT
fail() { echo "FAIL: $1"; cat "$TMP/app.log"; exit 1; }
wait_for() { i=0; until eval "$1" >/dev/null 2>&1; do i=$((i+1)); [ $i -lt 60 ] || fail "timeout: $2"; sleep 0.5; done; echo "ok: $2"; }

mkdir "$TMP/www" "$TMP/dl"
head -c 3000000 /dev/urandom > "$TMP/www/one.bin"
cp "$TMP/www/one.bin" "$TMP/www/two.bin"
python3 -m http.server 18211 --bind 127.0.0.1 -d "$TMP/www" >/dev/null 2>&1 & WEB=$!
# Records webhook deliveries.
python3 -c '
import http.server,sys
class H(http.server.BaseHTTPRequestHandler):
    def do_POST(s):
        open(sys.argv[1],"ab").write(s.rfile.read(int(s.headers["content-length"]))+b"\n"); s.send_response(200); s.end_headers()
    def log_message(*a): pass
http.server.HTTPServer(("127.0.0.1",18212),H).serve_forever()' "$TMP/hooks" >/dev/null 2>&1 & HOOK=$!
aria2c --enable-rpc --rpc-listen-port=16800 --rpc-secret=s3cret --dir="$TMP/dl" --quiet & ARIA=$!
ARIADECK_BIND=127.0.0.1:18210 ADMIN_PASSWORD=testpass123 ARIA2_RPC_URL=http://127.0.0.1:16800/jsonrpc ARIA2_RPC_SECRET=s3cret "$BIN" >"$TMP/app.log" 2>&1 & APP=$!

wait_for "curl -sf $B/healthz" "server up"
[ "$(curl -s -o /dev/null -w '%{http_code}' $B/api/settings)" = 401 ] && echo "ok: auth required" || fail auth
curl -sf -c "$TMP/c" -H "$H" -H 'Content-Type: application/json' -d '{"username":"admin","password":"testpass123"}' $B/api/login >/dev/null || fail login
api() { m=$1; p=$2; shift 2; curl -sf -b "$TMP/c" -H "$H" -H 'Content-Type: application/json' -X "$m" "$B/api$p" "$@"; }
[ "$(curl -s -o /dev/null -w '%{http_code}' -b "$TMP/c" -X POST $B/api/actions/purge)" = 403 ] && echo "ok: csrf blocked" || fail csrf

api GET /settings > "$TMP/s.json"
grep -q '"rpc_secret":"\*\*\*\*\*\*\*\*"' "$TMP/s.json" && echo "ok: secret masked" || fail mask
python3 - "$TMP/s.json" <<'PY'
import json,sys
s=json.load(open(sys.argv[1]))
s["webhook"]={"enabled":True,"url":"http://127.0.0.1:18212/"}
s["aria2_options"]["max-overall-download-limit"]="1M"
json.dump(s,open(sys.argv[1],"w"))
PY
api PUT /settings --data-binary @"$TMP/s.json" | grep -q '"warning":null' && echo "ok: settings applied live" || fail settings

api POST /downloads -d '{"uris":["http://127.0.0.1:18211/one.bin","http://127.0.0.1:18211/two.bin"]}' >/dev/null || fail add
sleep 1
curl -s -d '{"jsonrpc":"2.0","id":1,"method":"aria2.getGlobalStat","params":["token:s3cret"]}' http://127.0.0.1:16800/jsonrpc > "$TMP/stat"
grep -q '"numActive":"1"' "$TMP/stat" && grep -q '"numWaiting":"1"' "$TMP/stat" && echo "ok: queue of one" || fail "queue $(cat "$TMP/stat")"
wait_for "cmp $TMP/www/two.bin $TMP/dl/two.bin && [ \$(api GET /history | grep -o '\"status\":\"complete\"' | wc -l) -ge 2 ]" "both completed and recorded"
wait_for "grep -q '\"event\":\"complete\"' $TMP/hooks" "webhook notified"

[ "$(curl -s -o /dev/null -w '%{http_code}' -b "$TMP/c" -H "$H" -H 'Content-Type: application/json' -d '{"uris":["file:///etc/passwd"]}' $B/api/downloads)" = 400 ] && echo "ok: bad scheme rejected" || fail scheme
api POST /schedules -d '{"name":"t","uris":["http://127.0.0.1:18211/one.bin"],"run_at":"2000-01-01T00:00:00Z"}' >/dev/null || fail schedule
wait_for "api GET /schedules | grep -q '\"enabled\":false'" "schedule fired"
wait_for "api GET '/speed?minutes=5' | grep -q '\"down\"'" "speed samples stored"
GID=$(api GET /history | grep -o '"gid":"[0-9a-f]*"' | tail -1 | cut -d'"' -f4)
wait_for "api GET /downloads/$GID/speed | grep -q '\"down\"'" "per-download speed stored"
echo "ALL PASSED"
