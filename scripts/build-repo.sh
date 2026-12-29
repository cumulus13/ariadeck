#!/bin/sh
# Turn a folder of packages into signed apt, dnf/zypper, pacman and apk repositories.
# usage: GPG_KEY_FILE=k.asc APK_KEY_FILE=ariadeck.rsa REPO_URL=https://... build-repo.sh PKGDIR SITE
# Keys must have no passphrase. Needs apt-ftparchive, createrepo_c, repo-add, gpg, openssl,
# and either apk + abuild-sign or docker.
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
PKGS=$(cd "$1" && pwd)
mkdir -p "$2"
SITE=$(cd "$2" && pwd)
: "${GPG_KEY_FILE:?}" "${APK_KEY_FILE:?}" "${REPO_URL:?}"

GNUPGHOME=$(mktemp -d)
export GNUPGHOME
trap 'gpgconf --kill all >/dev/null 2>&1 || true; rm -rf "$GNUPGHOME"' EXIT
gpg --batch --quiet --import "$GPG_KEY_FILE"
mkdir -p "$SITE/keys"
gpg --batch --armor --export > "$SITE/keys/ariadeck.asc"
gpg --batch --export > "$SITE/keys/ariadeck.gpg"
openssl rsa -in "$APK_KEY_FILE" -pubout -out "$SITE/keys/ariadeck.rsa.pub" 2>/dev/null

# apt
mkdir -p "$SITE/apt/pool"
cp "$PKGS"/*.deb "$SITE/apt/pool/"
(
	cd "$SITE/apt"
	for arch in amd64 arm64; do
		dir=dists/stable/main/binary-$arch
		mkdir -p "$dir"
		apt-ftparchive --arch "$arch" packages pool > "$dir/Packages"
		gzip -9cn "$dir/Packages" > "$dir/Packages.gz"
	done
	apt-ftparchive -o APT::FTPArchive::Release::Origin=AriaDeck -o APT::FTPArchive::Release::Suite=stable \
		-o APT::FTPArchive::Release::Codename=stable -o APT::FTPArchive::Release::Components=main \
		-o "APT::FTPArchive::Release::Architectures=amd64 arm64" release dists/stable > "$GNUPGHOME/Release"
	cp "$GNUPGHOME/Release" dists/stable/Release
	gpg --batch --yes --clearsign -o dists/stable/InRelease dists/stable/Release
	gpg --batch --yes --armor --detach-sign -o dists/stable/Release.gpg dists/stable/Release
)

# rpm and pacman
for arch in x86_64 aarch64; do
	mkdir -p "$SITE/rpm/$arch" "$SITE/arch/$arch" "$SITE/alpine/$arch"
	if ls "$PKGS"/*."$arch".rpm >/dev/null 2>&1; then
		cp "$PKGS"/*."$arch".rpm "$SITE/rpm/$arch/"
		createrepo_c --quiet "$SITE/rpm/$arch"
		gpg --batch --yes --armor --detach-sign "$SITE/rpm/$arch/repodata/repomd.xml"
	fi
	if ls "$PKGS"/*-"$arch".pkg.tar.zst >/dev/null 2>&1; then
		cp "$PKGS"/*-"$arch".pkg.tar.zst "$SITE/arch/$arch/"
		(
			cd "$SITE/arch/$arch"
			for p in *.pkg.tar.zst; do gpg --batch --yes --detach-sign "$p"; done
			# Oldest first, so the newest version wins in the database.
			ls *.pkg.tar.zst | sort -V | xargs repo-add -q ariadeck.db.tar.gz
			# Pages does not serve symlinks reliably: publish real files.
			for f in ariadeck.db ariadeck.files; do rm -f "$f"; cp "$f.tar.gz" "$f"; gpg --batch --yes --detach-sign "$f"; done
		)
	fi
done

# apk: file names must be name-version.apk inside one folder per architecture
for arch in x86_64 aarch64; do
	for p in "$PKGS"/ariadeck_*_"$arch".apk; do
		[ -f "$p" ] || continue
		v=${p##*/ariadeck_}
		cp "$p" "$SITE/alpine/$arch/ariadeck-${v%_"$arch".apk}.apk"
	done
done
index='for d in x86_64 aarch64; do
	ls "$d"/*.apk >/dev/null 2>&1 || continue
	(cd "$d" && apk index --allow-untrusted --rewrite-arch "$d" -o APKINDEX.tar.gz ./*.apk && abuild-sign -k "$KEY" APKINDEX.tar.gz)
done'
if command -v apk >/dev/null 2>&1 && command -v abuild-sign >/dev/null 2>&1; then
	(cd "$SITE/alpine" && KEY=$(realpath "$APK_KEY_FILE") sh -ec "$index")
else
	keydir=$(cd "$(dirname "$APK_KEY_FILE")" && pwd)
	docker run --rm -v "$SITE/alpine:/repo" -v "$keydir:/keys:ro" -w /repo -e KEY="/keys/$(basename "$APK_KEY_FILE")" \
		-e PUB="$(cat "$SITE/keys/ariadeck.rsa.pub")" alpine:3.23 sh -ec "
		apk add --quiet abuild
		cp \"\$KEY\" /tmp/ariadeck.rsa; printf '%s\n' \"\$PUB\" > /tmp/ariadeck.rsa.pub; KEY=/tmp/ariadeck.rsa
		$index
		chown -R $(id -u):$(id -g) /repo"
fi

sed "s|@REPO_URL@|${REPO_URL%/}|g" "$ROOT/packaging/install.sh" > "$SITE/install.sh"
cat > "$SITE/index.html" <<HTML
<!doctype html><meta charset="utf-8"><title>AriaDeck packages</title>
<h1>AriaDeck packages</h1>
<pre>curl -fsSL ${REPO_URL%/}/install.sh | sudo sh</pre>
<p><a href="https://github.com/cumulus13/ariadeck">Source and manual setup</a></p>
HTML
touch "$SITE/.nojekyll"
