#!/bin/sh
# Build deb, rpm, apk and Arch packages with nfpm from prebuilt static binaries.
# Expects dist/amd64 and/or dist/arm64. Signs rpm and apk when GPG_KEY_FILE / APK_KEY_FILE are set.
set -eu
cd "$(dirname "$0")/.."
OUT=${1:-packages}
VERSION=${VERSION:-$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)}
mkdir -p "$OUT"
CONF=$(mktemp)
trap 'rm -f "$CONF"' EXIT
built=0
for arch in amd64 arm64; do
	[ -f "dist/$arch/ariadeck" ] || continue
	sed -e "s|@ARCH@|$arch|" -e "s|@VERSION@|$VERSION|" -e "s|@BIN@|dist/$arch|" packaging/nfpm.yaml > "$CONF"
	if [ -n "${GPG_KEY_FILE:-}" ]; then
		printf 'rpm:\n  signature:\n    key_file: %s\n' "$GPG_KEY_FILE" >> "$CONF"
	fi
	if [ -n "${APK_KEY_FILE:-}" ]; then
		printf 'apk:\n  signature:\n    key_file: %s\n    key_name: ariadeck\n' "$APK_KEY_FILE" >> "$CONF"
	fi
	for format in deb rpm apk archlinux; do
		nfpm package --config "$CONF" --packager "$format" --target "$OUT/"
	done
	built=1
done
[ "$built" = 1 ] || { echo "no binaries under dist/" >&2; exit 1; }
