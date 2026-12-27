# Configuration

## Environment (bootstrap)
| Variable | Default | Notes |
|---|---|---|
| DATABASE_URL | required | PostgreSQL connection URL |
| ARIADECK_BIND | 127.0.0.1:8210 | listen address |
| ADMIN_USERNAME / ADMIN_PASSWORD | admin / random | first run only |
| ARIA2_RPC_URL / ARIA2_RPC_SECRET | localhost:6800 / empty | first run only, then edit in Settings |
| COOKIE_SECURE | false | `true` behind HTTPS |
| RUST_LOG | info | log filter |

Forgot the password: `ariadeck reset-password` (with `DATABASE_URL`, and `ADMIN_USERNAME` if changed).

## Live settings
Stored in `app_settings` (one JSONB row). Saving in the UI, or updating the row in SQL, takes effect
immediately through `LISTEN/NOTIFY`. Invalid rows are ignored and logged.

**aria2 options** are sent with `aria2.changeGlobalOption`, on save and on every reconnect.
`max-concurrent-downloads` is the queue size. Deleting a line does not reset aria2; set the value you want.
Options starting with `on-` or `rpc-`, and file-related ones such as `log` or `conf-path`, are refused.
Startup-only aria2 options (ports, session file) belong on the aria2 command line.

## Notifications
| Channel | Setup |
|---|---|
| Growl | host, port 23053, password; enable network notifications in Growl |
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

## 👤 Author
        
[Hadi Cahyadi](mailto:cumulus13@gmail.com)
    

[![Buy Me a Coffee](https://www.buymeacoffee.com/assets/img/custom_images/orange_img.png)](https://www.buymeacoffee.com/cumulus13)

[![Donate via Ko-fi](https://ko-fi.com/img/githubbutton_sm.svg)](https://ko-fi.com/cumulus13)
 
[Support me on Patreon](https://www.patreon.com/cumulus13)