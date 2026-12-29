# HTTP API

All routes are under `/api`. Sign in first and keep the cookie. Every non-GET request needs `X-AriaDeck: 1`.
Errors are `{"error": "..."}`.

| Method and path | Purpose |
|---|---|
| POST /login `{username,password}`, POST /logout | session |
| POST /password `{current,new}` | change password, ends all sessions |
| GET /events | server-sent events: `snapshot`, `toast`, `settings` |
| POST /downloads `{uris[],options{}}` or `{torrent}` / `{metalink}` (base64) | add |
| GET, DELETE /downloads/{gid} | details, remove |
| GET /downloads/{gid}/speed | recorded speed of one download |
| POST /downloads/{gid}/{pause,resume,up,down,top} | control |
| POST /actions/{pause-all,resume-all,purge} | bulk |
| GET /speed?minutes=60 | averaged samples (max 10080) |
| GET /history?q=&page=0, DELETE /history | history |
| GET, POST /schedules `{name,uris[],run_at,repeat_secs?,options{}}`; DELETE /schedules/{id} | schedules |
| GET, PUT /settings | settings; secrets read as `********`, sending that keeps them |
| GET /notifications | delivery log |
| POST /notifications/test/{channel} `<settings object>` | test the supplied values without saving |
| GET /aria2/options, PUT /aria2/options `{options{}}` | option catalogue with values; replace and apply |

`GET /healthz` (no login) checks the database.

## 👤 Author
        
[Hadi Cahyadi](mailto:cumulus13@gmail.com)
    

[![Buy Me a Coffee](https://www.buymeacoffee.com/assets/img/custom_images/orange_img.png)](https://www.buymeacoffee.com/cumulus13)

[![Donate via Ko-fi](https://ko-fi.com/img/githubbutton_sm.svg)](https://ko-fi.com/cumulus13)
 
[Support me on Patreon](https://www.patreon.com/cumulus13)
