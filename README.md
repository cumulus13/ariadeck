# AriaDeck

Self-hosted web dashboard for [aria2](https://aria2.github.io/), written in Rust (Axum) with PostgreSQL.

<p align="center">
  <a href="https://raw.githubusercontent.com/licface15/images/refs/heads/main/ariadeck/demo.png" target="_blank">
    <img src="https://raw.githubusercontent.com/licface15/images/refs/heads/main/ariadeck/demo.png" width="100%" alt="Screenshot">
  </a>
</p>

## Features
- Download queue (default: one at a time), reorder, pause, resume, remove; torrent and metalink upload
- Live speed graph, 1 h / 24 h / 7 d history, per-download sparklines
- Persistent history with search and re-download
- One-off and repeating scheduled downloads; weekly pause or speed-limit windows
- Notifications: Growl (GNTP), Telegram, email (Gmail app password), ntfy, webhook, in-app
- Settings apply live; every aria2c option has its own input field
- Managed mode: AriaDeck runs aria2c, so startup-only options work too
- Argon2 login, light and dark theme, single static binary with the UI embedded

## Install on Linux
```sh
curl -fsSL https://cumulus13.github.io/ariadeck/install.sh | sudo sh
```
Available after the first release, see [docs/PACKAGING.md](docs/PACKAGING.md).

## Quick start (no Docker)
Requires PostgreSQL 14+ and aria2 1.36+.

```sh
aria2c --enable-rpc --rpc-secret=CHANGE_ME --dir="$HOME/Downloads" &
cargo install ariadeck          # after the first crates.io release; or: cargo install --path .
export DATABASE_URL=postgres://user:pass@localhost/ariadeck
export ARIA2_RPC_SECRET=CHANGE_ME
ariadeck
```

Windows (cmd):

```bat
set DATABASE_URL=postgres://user:pass@server/ariadeck
set ARIA2_RPC_SECRET=CHANGE_ME
ariadeck.exe
```

Open http://127.0.0.1:8210. The first run prints the generated `admin` password
(or set `ADMIN_PASSWORD`, at least 8 characters).

## Managed mode (all aria2 options)
Do not start aria2c yourself; let AriaDeck run it. Windows (cmd), with `aria2c.exe` on PATH:

```bat
set DATABASE_URL=postgres://user:pass@server/ariadeck
set ARIA2_MANAGED=true
set ARIA2_RPC_SECRET=CHANGE_ME
ariadeck.exe
```

Set `ARIA2_CONF` to import an existing `aria2.conf` once. Set `dir` on the aria2 options page.

## Terminal client
`ariadeck-cli` talks to the same API as the web UI.

```sh
ariadeck-cli login admin          # once; --url http://host:8210 for a remote server
ariadeck-cli                      # interactive mode, press ? for keys
ariadeck-cli add "https://example.com/file.iso" --limit 2M
```

See [docs/CLI.md](docs/CLI.md).

## Documentation
[Installation](docs/INSTALL.md) · [Configuration](docs/CONFIGURATION.md) · [API](docs/API.md) ·
[Architecture](docs/ARCHITECTURE.md) · [Security](SECURITY.md) · [Changelog](CHANGELOG.md)

## 👤 Author
        
[Hadi Cahyadi](mailto:cumulus13@gmail.com)
    

[![Buy Me a Coffee](https://www.buymeacoffee.com/assets/img/custom_images/orange_img.png)](https://www.buymeacoffee.com/cumulus13)

[![Donate via Ko-fi](https://ko-fi.com/img/githubbutton_sm.svg)](https://ko-fi.com/cumulus13)
 
[Support me on Patreon](https://www.patreon.com/cumulus13)
