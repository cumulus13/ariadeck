#!/bin/sh
# Add the AriaDeck package repository and install. Run as root.
set -eu
URL=@REPO_URL@
[ "$(id -u)" = 0 ] || { echo "run as root (sudo sh)" >&2; exit 1; }

fetch() { # url destination
	if command -v curl >/dev/null 2>&1; then curl -fsSL "$1" -o "$2"; else wget -qO "$2" "$1"; fi
}

if command -v apt-get >/dev/null 2>&1; then
	mkdir -p /etc/apt/keyrings
	fetch "$URL/keys/ariadeck.gpg" /etc/apt/keyrings/ariadeck.gpg
	echo "deb [signed-by=/etc/apt/keyrings/ariadeck.gpg] $URL/apt stable main" > /etc/apt/sources.list.d/ariadeck.list
	apt-get update
	apt-get install -y ariadeck
elif command -v apk >/dev/null 2>&1; then
	# aria2 lives in Alpine's "community" repository, which must be enabled.
	fetch "$URL/keys/ariadeck.rsa.pub" /etc/apk/keys/ariadeck.rsa.pub
	grep -qxF "$URL/alpine" /etc/apk/repositories || echo "$URL/alpine" >> /etc/apk/repositories
	apk update
	apk add ariadeck
elif command -v pacman >/dev/null 2>&1; then
	key=$(mktemp)
	fetch "$URL/keys/ariadeck.asc" "$key"
	pacman-key --add "$key"
	pacman-key --lsign-key "$(gpg --show-keys --with-colons "$key" | awk -F: '/^fpr/{print $10; exit}')"
	rm -f "$key"
	grep -q '^\[ariadeck\]' /etc/pacman.conf || printf '\n[ariadeck]\nServer = %s/arch/$arch\n' "$URL" >> /etc/pacman.conf
	pacman -Sy --noconfirm ariadeck
else
	repo="[ariadeck]
name=AriaDeck
baseurl=$URL/rpm/\$basearch
enabled=1
gpgcheck=1
repo_gpgcheck=1
gpgkey=$URL/keys/ariadeck.asc"
	if command -v dnf >/dev/null 2>&1; then
		printf '%s\n' "$repo" > /etc/yum.repos.d/ariadeck.repo
		dnf install -y ariadeck
	elif command -v zypper >/dev/null 2>&1; then
		printf '%s\n' "$repo" > /etc/zypp/repos.d/ariadeck.repo
		rpm --import "$URL/keys/ariadeck.asc"
		zypper --non-interactive --gpg-auto-import-keys install ariadeck
	else
		echo "no supported package manager found; download a tarball from GitHub releases" >&2
		exit 1
	fi
fi
echo "Installed. Edit /etc/ariadeck/ariadeck.env, then start the 'ariadeck' service."
