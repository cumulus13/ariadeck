# Packages and repositories

Every release carries `.deb`, `.rpm`, `.apk` and Arch packages for amd64 and arm64. A signed repository
for all of them is published to GitHub Pages.

## Once, on your own machine
1. `sh scripts/gen-keys.sh` (Linux, WSL or Git Bash; needs gpg and openssl).
2. Run the two `gh secret set` commands it prints.
3. Repository Settings → Pages → Source: **GitHub Actions**.
4. Settings → Environments → `github-pages`: allow tags matching `v*` as well as `master`.

The keys have no passphrase so that CI can use them. Keep an offline copy: if they are lost, every user
has to import a new key.

## Install (end users)
```sh
curl -fsSL https://cumulus13.github.io/ariadeck/install.sh | sudo sh
```
The script adds the repository for apt, apk, pacman, dnf, yum or zypper and installs `ariadeck`.
Afterwards upgrades come through the normal package manager. Alpine needs the `community` repository
(for aria2). Without a repository, download a package from GitHub releases:
`sudo apt install ./ariadeck_*.deb`, `sudo dnf install ./ariadeck-*.rpm`,
`apk add --allow-untrusted ./ariadeck_*.apk`, `sudo pacman -U ariadeck-*.pkg.tar.zst`.

## After installing
Edit `/etc/ariadeck/ariadeck.env` (PostgreSQL URL, RPC secret), then
`sudo systemctl enable --now ariadeck`, or on Alpine `rc-update add ariadeck && rc-service ariadeck start`.

## Official distribution archives
A workflow cannot put a package into these; each needs a submission and review started by you.

| Target | What you do |
|---|---|
| Debian, then Ubuntu | file an ITP, package from source with the Rust dependencies, find a sponsor |
| Ubuntu PPA | Launchpad account, source package with vendored crates, `debsign` and `dput` locally |
| Alpine aports | write an APKBUILD and open a merge request on gitlab.alpinelinux.org |
| Fedora | package review request and a sponsor |
| Arch AUR | create an account and SSH key, push a `PKGBUILD` (`ariadeck-bin`) |

## Line endings
After adding `.gitattributes` to an existing clone run `git add --renormalize .` and commit.
