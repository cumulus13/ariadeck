# Installation

## Docker Compose
The image packages a prebuilt Alpine (musl) binary; it never compiles.

1. Push the repository and let the `build` workflow finish on `master`.
2. `sh scripts/fetch-binary.sh amd64` (or `arm64`); needs `gh auth login`.
3. `cp .env.example .env` and fill in the values.
4. `docker compose up -d --build`
5. If `ADMIN_PASSWORD` was empty: `docker compose logs ariadeck`.

Without `gh`, download the `linux-amd64` artifact from the Actions page into `dist/amd64/`.
Alternatively replace `build: .` with `image: ghcr.io/cumulus13/ariadeck:latest` (exists after a tag release).

The UI is published on localhost only. For remote access, put it behind an HTTPS reverse proxy and
set `COOKIE_SECURE=true`. Disable response buffering for `/api/events` (nginx: `proxy_buffering off;`).

## systemd
```ini
[Unit]
After=network-online.target postgresql.service
[Service]
EnvironmentFile=/etc/ariadeck.env
ExecStart=/usr/local/bin/ariadeck
Restart=on-failure
DynamicUser=yes
[Install]
WantedBy=multi-user.target
```

## Keeping the queue across aria2 restarts
Managed mode (the Docker default) does this automatically. For an external aria2:

Run aria2 with `--input-file=FILE --save-session=FILE --save-session-interval=30` (create the file first).
Without it, unfinished entries are marked `lost` in History.

## Releasing
Set the repository secret `CARGO_REGISTRY_TOKEN`, then `git tag v0.1.0 && git push origin v0.1.0`.

## 👤 Author
        
[Hadi Cahyadi](mailto:cumulus13@gmail.com)
    

[![Buy Me a Coffee](https://www.buymeacoffee.com/assets/img/custom_images/orange_img.png)](https://www.buymeacoffee.com/cumulus13)

[![Donate via Ko-fi](https://ko-fi.com/img/githubbutton_sm.svg)](https://ko-fi.com/cumulus13)
 
[Support me on Patreon](https://www.patreon.com/cumulus13)
