#!/bin/sh
# Download the Alpine binary built by the latest successful workflow run on master.
# Needs the GitHub CLI (gh). Usage: scripts/fetch-binary.sh [amd64|arm64]
set -eu
ARCH=${1:-amd64}
REPO=${REPO:-cumulus13/ariadeck}
RUN=$(gh run list -R "$REPO" -w build.yml -b master -s success -L 1 --json databaseId -q '.[0].databaseId')
[ -n "$RUN" ] || { echo "no successful run found" >&2; exit 1; }
mkdir -p "dist/$ARCH"
gh run download "$RUN" -R "$REPO" -n "linux-$ARCH" -D "dist/$ARCH"
chmod +x "dist/$ARCH/ariadeck" "dist/$ARCH/ariadeck-cli"
