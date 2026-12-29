#!/bin/sh
# deb passes "remove"/"upgrade", rpm passes 0 (erase) or 1 (upgrade); keep running on upgrades.
case "${1:-}" in upgrade|1) exit 0 ;; esac
if command -v systemctl >/dev/null 2>&1; then
	systemctl disable --now ariadeck >/dev/null 2>&1 || true
elif command -v rc-service >/dev/null 2>&1; then
	rc-service ariadeck stop >/dev/null 2>&1 || true
	rc-update del ariadeck >/dev/null 2>&1 || true
fi
exit 0
