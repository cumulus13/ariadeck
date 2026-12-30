#!/bin/sh
# Build the aport inside Alpine, then push a branch to your aports fork and open a merge request.
# Runs inside an alpine:edge container as root. env: VERSION, GITLAB_TOKEN, ALPINE_FORK (user/aports)
set -eu
: "${VERSION:?}" "${GITLAB_TOKEN:?}" "${ALPINE_FORK:?}"
ROOT=$(cd "$(dirname "$0")/.." && pwd)
apk add --quiet alpine-sdk git
git config --global user.name "Hadi Cahyadi"
git config --global user.email "cumulus13@gmail.com"
git clone --quiet --filter=blob:none https://gitlab.alpinelinux.org/alpine/aports.git /tmp/aports
cd /tmp/aports
dir=$(ls -d main/ariadeck community/ariadeck testing/ariadeck 2>/dev/null | head -n 1 || true)
if [ -n "$dir" ]; then message="$dir: upgrade to $VERSION"; else dir=testing/ariadeck; message="$dir: new aport"; fi
git checkout -q -b "ariadeck-$VERSION"
mkdir -p "$dir"
sed "s|@VERSION@|$VERSION|" "$ROOT/packaging/alpine/APKBUILD" > "$dir/APKBUILD"
cp "$ROOT/packaging/alpine/ariadeck.pre-install" "$dir/"
abuild-keygen -a -n
cp "$HOME"/.abuild/*.rsa.pub /etc/apk/keys/
# -F permits running as root.
(cd "$dir" && abuild -F checksum && abuild -F -r)
git add "$dir"
git commit -q -m "$message"
git push -f -o merge_request.create -o merge_request.target=master -o merge_request.target_project=alpine/aports \
	-o "merge_request.title=$message" \
	"https://oauth2:$GITLAB_TOKEN@gitlab.alpinelinux.org/$ALPINE_FORK.git" "ariadeck-$VERSION"
