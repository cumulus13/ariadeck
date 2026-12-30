#!/bin/sh
# Export the committed source plus vendored crates, for builders that have no network.
# usage: make-source.sh VERSION OUTDIR   -> OUTDIR/ariadeck-VERSION/ (with vendor/)
set -eu
VERSION=$1
mkdir -p "$2"
OUT=$(cd "$2" && pwd)
cd "$(dirname "$0")/.."
SRC="$OUT/ariadeck-$VERSION"
rm -rf "$SRC"
mkdir -p "$SRC"
git archive HEAD | tar -x -C "$SRC"
# The tag is authoritative for the version.
sed -i "0,/^version = \".*\"/s//version = \"$VERSION\"/" "$SRC/Cargo.toml"
(cd "$SRC" && cargo update --quiet --package ariadeck && cargo vendor --quiet --locked vendor >/dev/null)
