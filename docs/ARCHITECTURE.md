# Architecture

```
browser --HTTP/SSE--> ariadeck --JSON-RPC--> aria2c
                         |
                     PostgreSQL
```

| Module | Role |
|---|---|
| monitor | polls aria2, writes history and speed samples, detects events, broadcasts snapshots |
| scheduler | claims due jobs atomically, applies bandwidth windows |
| notify | channel delivery with retries and a log |
| state | settings in a watch channel, reloaded by PostgreSQL NOTIFY |
| api / auth | routes, sessions (hashed tokens), CSRF header, login throttling |

**Why Axum:** first-party Tokio/Tower project with built-in SSE and simple middleware. Loco's scaffolding
and ORM add little for a single-purpose service; Actix Web would also work but brings its own runtime layer.

**Why no Redis:** one process serves one user base. Sessions, settings and history are in PostgreSQL;
live fan-out is an in-process broadcast channel. Redis would only matter with several AriaDeck replicas,
and running replicas against one aria2 is not supported (events would be sent twice).

**Queue:** aria2 queues natively, so AriaDeck sets `max-concurrent-downloads` instead of keeping a second queue.

## 👤 Author
        
[Hadi Cahyadi](mailto:cumulus13@gmail.com)
    

[![Buy Me a Coffee](https://www.buymeacoffee.com/assets/img/custom_images/orange_img.png)](https://www.buymeacoffee.com/cumulus13)

[![Donate via Ko-fi](https://ko-fi.com/img/githubbutton_sm.svg)](https://ko-fi.com/cumulus13)
 
[Support me on Patreon](https://www.patreon.com/cumulus13)