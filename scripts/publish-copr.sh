#!/bin/sh
# Build a source RPM and submit it to Fedora COPR.
# env: VERSION, COPR_PROJECT (owner/name). Reads ~/.config/copr. NO_UPLOAD=1 builds only.
set -eu
: "${VERSION:?}"
ROOT=$(cd "$(dirname "$0")/.." && pwd)
W=${WORK:-$(mktemp -d)}
sh "$ROOT/scripts/make-source.sh" "$VERSION" "$W"
mkdir -p "$W/SOURCES" "$W/SPECS"
tar -C "$W/ariadeck-$VERSION" -cJf "$W/SOURCES/ariadeck-$VERSION-vendor.tar.xz" vendor
tar -C "$W" --exclude="ariadeck-$VERSION/vendor" -czf "$W/SOURCES/ariadeck-$VERSION.tar.gz" "ariadeck-$VERSION"
sed -e "s|@VERSION@|$VERSION|g" -e "s|@DATE@|$(LC_ALL=C date '+%a %b %d %Y')|" "$ROOT/packaging/rpm/ariadeck.spec" > "$W/SPECS/ariadeck.spec"
rpmbuild --define "_topdir $W" -bs "$W/SPECS/ariadeck.spec"
[ "${NO_UPLOAD:-0}" = 1 ] && exit 0
: "${COPR_PROJECT:?}"
copr-cli build "$COPR_PROJECT" "$W"/SRPMS/*.src.rpm
