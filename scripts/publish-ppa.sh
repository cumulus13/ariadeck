#!/bin/sh
# Build a signed Debian source package and upload it to a Launchpad PPA.
# env: VERSION, PPA (ppa:user/name), KEY_ID, SERIES (default noble). NO_UPLOAD=1 builds unsigned only.
set -eu
: "${VERSION:?}"
SERIES=${SERIES:-noble}
ROOT=$(cd "$(dirname "$0")/.." && pwd)
W=${WORK:-$(mktemp -d)}
sh "$ROOT/scripts/make-source.sh" "$VERSION" "$W"
S="$W/ariadeck-$VERSION"
cp -r "$ROOT/packaging/debian" "$S/debian"
chmod +x "$S/debian/rules"
cp "$ROOT/packaging/scripts/postinstall.sh" "$S/debian/ariadeck.postinst"
printf '\n#DEBHELPER#\n' >> "$S/debian/ariadeck.postinst"
printf 'ariadeck (%s~%s1) %s; urgency=medium\n\n  * Release %s.\n\n -- Hadi Cahyadi <cumulus13@gmail.com>  %s\n' \
	"$VERSION" "$SERIES" "$SERIES" "$VERSION" "$(date -R)" > "$S/debian/changelog"
cd "$S"
if [ "${NO_UPLOAD:-0}" = 1 ]; then
	dpkg-buildpackage -S -d -us -uc
	exit 0
fi
: "${PPA:?}" "${KEY_ID:?}"
dpkg-buildpackage -S -d -sa "-k$KEY_ID"
dput "$PPA" "$W/ariadeck_${VERSION}~${SERIES}1_source.changes"
