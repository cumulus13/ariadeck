# Configuration

## Environment (bootstrap)
| Variable | Default | Notes |
|---|---|---|
| DATABASE_URL | required | PostgreSQL connection URL |
| ARIADECK_BIND | 127.0.0.1:8210 | listen address |
| ADMIN_USERNAME / ADMIN_PASSWORD | admin / random | first run only |
| ARIA2_RPC_URL / ARIA2_RPC_SECRET | localhost:6800 / empty | first run only, then edit in Settings |
| COOKIE_SECURE | false | `true` behind HTTPS |
| ARIA2_MANAGED | false | run aria2c as a child process |
| ARIA2_BIN | aria2c | executable used in managed mode |
| ARIADECK_DATA | ariadeck-data | generated aria2.conf, session, console log |
| ARIA2_CONF | none | existing aria2.conf, imported once, never modified |
| ARIA2_ALLOW_HOOKS | false | allow `on-download-*` (these run programs on the host) |
| RUST_LOG | info | log filter |

Forgot the password: `ariadeck reset-password` (with `DATABASE_URL`, and `ADMIN_USERNAME` if changed).

## Live settings
Stored in `app_settings` (one JSONB row). Saving in the UI, or updating the row in SQL, takes effect
immediately through `LISTEN/NOTIFY`. Invalid rows are ignored and logged.

## aria2 options
The "aria2 options" page has one field per option. An empty field means aria2's default.
`max-concurrent-downloads` is the queue size.

| Option kind | External aria2 | Managed aria2 |
|---|---|---|
| Instant | `changeGlobalOption` | `changeGlobalOption` |
| Startup-only | stored, not applied | aria2 restarts; the queue is restored from the session |

A configuration that aria2 refuses is rolled back and its error shown.
`rpc-listen-port` and `rpc-secret` come from Settings; process-control options are reserved.

## Notifications
| Channel | Setup |
|---|---|
| Growl | host, port 23053, password, icon type (auto, binary, dataurl, url, none), optional custom icon |
| Telegram | create a bot with @BotFather, send it a message, use your chat ID |
| Gmail | smtp.gmail.com, port 587, 2-Step Verification plus an app password |
| ntfy | full topic URL, optional access token |
| Webhook | receives `{"source","event","title","message"}` as JSON |

Events: added, started, paused, resumed, complete, error, removed, scheduled, schedule_error,
aria2_down, aria2_up. Unticking an event silences it everywhere. Failed sends are tried three times.

## Schedules and windows
Schedule times are picked in the browser's local time. A repeat missed while offline runs once, then
continues on its original rhythm. Windows use the configured timezone; a window ending before it starts
runs overnight and belongs to its starting day. Pause windows also pause downloads added during them,
and resume only what they paused.

The "Send test" buttons use the values in the form, saved or not.

## 👤 Author
        
[Hadi Cahyadi](mailto:cumulus13@gmail.com)
    

[![Buy Me a Coffee](https://www.buymeacoffee.com/assets/img/custom_images/orange_img.png)](https://www.buymeacoffee.com/cumulus13)

[![Donate via Ko-fi](https://ko-fi.com/img/githubbutton_sm.svg)](https://ko-fi.com/cumulus13)
 
[Support me on Patreon](https://www.patreon.com/cumulus13)

## Several aria2 servers
Settings → **More aria2 servers** → Add server (name, RPC URL, secret) → Save. Choose one in the header dropdown.
CLI: `ariadeck-cli servers add nas http://192.168.1.5:6800/jsonrpc --secret S`, then `--server nas`
(or `ARIADECK_SERVER=nas`); in the interactive mode press `s`.

Every server is monitored at the same time, with its own queue, history, speed graph, schedules and aria2 options.
Bandwidth windows and notification settings apply to all. `ARIA2_MANAGED` runs only the first (primary) server;
other servers accept only the options aria2 can change while running. Removing a server hides its history.
