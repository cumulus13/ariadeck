#!/bin/sh
# Run ONCE on your own machine (Linux, WSL or Git Bash). Creates the repository signing keys.
set -eu
OUT=${1:-"$HOME/ariadeck-keys"}
mkdir -p "$OUT"
chmod 700 "$OUT"
[ ! -e "$OUT/gpg-private.asc" ] || { echo "$OUT already holds keys; not overwriting" >&2; exit 1; }
GNUPGHOME=$(mktemp -d)
export GNUPGHOME
trap 'gpgconf --kill all >/dev/null 2>&1 || true; rm -rf "$GNUPGHOME"' EXIT
gpg --batch --passphrase '' --quick-gen-key "AriaDeck packages <cumulus13@gmail.com>" rsa4096 sign never
gpg --batch --armor --export-secret-keys > "$OUT/gpg-private.asc"
openssl genrsa -out "$OUT/ariadeck.rsa" 4096 2>/dev/null
chmod 600 "$OUT"/*
cat <<MSG
Keys written to $OUT. Back them up offline; never commit them.
  gh secret set GPG_PRIVATE_KEY -R cumulus13/ariadeck < "$OUT/gpg-private.asc"
  gh secret set APK_PRIVATE_KEY -R cumulus13/ariadeck < "$OUT/ariadeck.rsa"
Then: repository Settings -> Pages -> Source: GitHub Actions
MSG
