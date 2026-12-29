#!/bin/sh
set -e
if ! id ariadeck >/dev/null 2>&1; then
	if command -v useradd >/dev/null 2>&1; then
		useradd --system --user-group --home-dir /var/lib/ariadeck --shell /usr/sbin/nologin ariadeck
	else
		addgroup -S ariadeck 2>/dev/null || true
		adduser -S -D -H -h /var/lib/ariadeck -s /sbin/nologin -G ariadeck ariadeck
	fi
fi
mkdir -p /var/lib/ariadeck
chown ariadeck:ariadeck /var/lib/ariadeck
chown root:ariadeck /etc/ariadeck/ariadeck.env
chmod 0640 /etc/ariadeck/ariadeck.env
if command -v systemctl >/dev/null 2>&1; then
	systemctl daemon-reload >/dev/null 2>&1 || true
	systemctl try-restart ariadeck >/dev/null 2>&1 || true
fi
echo "AriaDeck: edit /etc/ariadeck/ariadeck.env, then enable the 'ariadeck' service."
