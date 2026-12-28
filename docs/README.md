# AriaDeck

Self-hosted web dashboard for [aria2](https://aria2.github.io/), written in Rust (Axum) with PostgreSQL.

## Features
- Download queue (default: one at a time), reorder, pause, resume, remove; torrent and metalink upload
- Live speed graph, 1 h / 24 h / 7 d history, per-download sparklines
- Persistent history with search and re-download
- One-off and repeating scheduled downloads; weekly pause or speed-limit windows
- Notifications: Growl (GNTP), Telegram, email (Gmail app password), ntfy, webhook, in-app
- Settings apply live, to both AriaDeck and aria2
- Argon2 login, light and dark theme, single static binary with the UI embedded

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

## Documentation
[Installation](docs/INSTALL.md) · [Configuration](docs/CONFIGURATION.md) · [API](docs/API.md) ·
[Architecture](docs/ARCHITECTURE.md) · [Security](SECURITY.md) · [Changelog](CHANGELOG.md)

## 👤 Author
        
[Hadi Cahyadi](mailto:cumulus13@gmail.com)
    

[![Buy Me a Coffee](https://www.buymeacoffee.com/assets/img/custom_images/orange_img.png)](https://www.buymeacoffee.com/cumulus13)

[![Donate via Ko-fi](https://ko-fi.com/img/githubbutton_sm.svg)](https://ko-fi.com/cumulus13)
 
[Support me on Patreon](https://www.patreon.com/cumulus13)