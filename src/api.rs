use crate::{daemon, links, settings::DEFAULT, auth::{self, User}, error::{ApiError, ApiResult}, notify, settings::{option_allowed, Settings}, state::App};
use axum::{
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{header, HeaderValue},
    middleware,
    response::{sse::{Event, KeepAlive, Sse}, IntoResponse, Response},
    routing::{delete, get, post},
    Extension, Json, Router,
};
use chrono::{DateTime, Utc};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::convert::Infallible;
use tokio_stream::wrappers::BroadcastStream;

type Reply = ApiResult<Json<Value>>;
fn ok() -> Reply { Ok(Json(json!({ "ok": true }))) }

/// `?server=ID` on any route picks the aria2 server; without it, the primary one.
#[derive(Deserialize)]
struct Target { server: Option<String> }

impl Target {
    fn id(&self, app: &App) -> ApiResult<String> {
        let id = self.server.as_deref().filter(|s| !s.is_empty()).unwrap_or(DEFAULT);
        match app.cfg().connection(id) {
            Some(_) => Ok(id.to_string()),
            None => Err(ApiError(axum::http::StatusCode::NOT_FOUND, "unknown aria2 server".into())),
        }
    }
}

pub fn router(app: App) -> Router {
    let private = Router::new()
        .route("/events", get(events))
        .route("/downloads", post(add))
        .route("/downloads/{gid}", get(detail).delete(remove))
        .route("/downloads/{gid}/speed", get(download_speed))
        .route("/downloads/{gid}/{action}", post(action))
        .route("/actions/{action}", post(bulk))
        .route("/speed", get(speed))
        .route("/history", get(history).delete(clear_history))
        .route("/schedules", get(schedules).post(add_schedule))
        .route("/schedules/{id}", delete(delete_schedule))
        .route("/settings", get(get_settings).put(put_settings))
        .route("/notifications", get(notifications))
        .route("/notifications/test/{channel}", post(test_channel))
        .route("/password", post(password))
        .route("/aria2/options", get(get_options).put(put_options))
        .route_layer(middleware::from_fn_with_state(app.clone(), auth::require));

    Router::new()
        .nest("/api", private.route("/login", post(auth::login)).route("/logout", post(auth::logout)))
        .route("/", get(|| asset("text/html; charset=utf-8", include_str!("../web/index.html"))))
        .route("/app.js", get(|| asset("text/javascript; charset=utf-8", include_str!("../web/app.js"))))
        .route("/style.css", get(|| asset("text/css; charset=utf-8", include_str!("../web/style.css"))))
        .route("/healthz", get(health))
        .layer(DefaultBodyLimit::max(8 * 1024 * 1024))
        .layer(middleware::map_response(security_headers))
        .with_state(app)
}

async fn asset(kind: &'static str, body: &'static str) -> impl IntoResponse {
    ([(header::CONTENT_TYPE, kind), (header::CACHE_CONTROL, "no-cache")], body)
}

async fn security_headers(mut r: Response) -> Response {
    let h = r.headers_mut();
    h.insert("content-security-policy", HeaderValue::from_static("default-src 'self'; frame-ancestors 'none'; base-uri 'none'"));
    h.insert("x-content-type-options", HeaderValue::from_static("nosniff"));
    h.insert("referrer-policy", HeaderValue::from_static("no-referrer"));
    r
}

async fn health(State(app): State<App>) -> ApiResult<Json<Value>> {
    sqlx::query("SELECT 1").execute(&app.db).await?;
    Ok(Json(json!({ "ok": true, "version": env!("CARGO_PKG_VERSION") })))
}

async fn events(State(app): State<App>) -> impl IntoResponse {
    // A lagging client just misses old snapshots; the next one is complete.
    let stream = BroadcastStream::new(app.events.subscribe()).filter_map(|m| async move {
        m.ok().map(|v| Ok::<_, Infallible>(Event::default().data(v.to_string())))
    });
    Sse::new(stream).keep_alive(KeepAlive::default())
}

fn check_uris(uris: &[String]) -> ApiResult<Vec<String>> {
    let uris: Vec<String> = uris.iter().map(|u| links::normalize(u)).filter(|u| !u.is_empty()).collect();
    if uris.is_empty() { return Err(ApiError::bad("enter at least one link")); }
    for u in &uris {
        let lower = u.to_ascii_lowercase();
        if !["http://", "https://", "ftp://", "sftp://", "magnet:"].iter().any(|p| lower.starts_with(p)) {
            return Err(ApiError::bad(format!("unsupported link: {u}")));
        }
    }
    Ok(uris)
}

fn check_options(o: &Map<String, Value>) -> ApiResult<()> {
    match o.keys().find(|k| !option_allowed(k)) {
        Some(k) => Err(ApiError::bad(format!("option '{k}' is not allowed"))),
        None => Ok(()),
    }
}

#[derive(Deserialize)]
struct Add {
    #[serde(default)] uris: Vec<String>,
    #[serde(default)] options: Map<String, Value>,
    /// Base64 .torrent or .metalink file.
    torrent: Option<String>,
    metalink: Option<String>,
}

async fn add(State(app): State<App>, Query(t): Query<Target>, Json(a): Json<Add>) -> Reply {
    check_options(&a.options)?;
    let server = t.id(&app)?;
    let gids = if let Some(data) = a.torrent {
        vec![app.rpc(&server, "addTorrent", vec![json!(data), json!([]), json!(a.options)]).await?]
    } else if let Some(m) = a.metalink {
        vec![app.rpc(&server, "addMetalink", vec![json!(m), json!(a.options)]).await?]
    } else {
        let mut gids = Vec::new();
        for uri in check_uris(&a.uris)? {
            gids.push(app.rpc(&server, "addUri", vec![json!([uri]), json!(a.options)]).await?);
        }
        gids
    };
    Ok(Json(json!({ "gids": gids })))
}

async fn detail(State(app): State<App>, Query(t): Query<Target>, Path(gid): Path<String>) -> Reply {
    let server = t.id(&app)?;
    Ok(Json(app.rpc(&server, "tellStatus", vec![json!(gid)]).await?))
}

async fn remove(State(app): State<App>, Query(t): Query<Target>, Path(gid): Path<String>) -> Reply {
    let server = t.id(&app)?;
    let status = app.rpc(&server, "tellStatus", vec![json!(gid), json!(["status"])]).await?;
    let method = match status["status"].as_str() {
        Some("complete" | "error" | "removed") => "removeDownloadResult",
        _ => "forceRemove",
    };
    app.rpc(&server, method, vec![json!(gid)]).await?;
    ok()
}

async fn action(State(app): State<App>, Query(t): Query<Target>, Path((gid, action)): Path<(String, String)>) -> Reply {
    let server = t.id(&app)?;
    let (method, mut extra) = match action.as_str() {
        "pause" => ("forcePause", vec![]),
        "resume" => ("unpause", vec![]),
        "up" => ("changePosition", vec![json!(-1), json!("POS_CUR")]),
        "down" => ("changePosition", vec![json!(1), json!("POS_CUR")]),
        "top" => ("changePosition", vec![json!(0), json!("POS_SET")]),
        _ => return Err(ApiError::bad("unknown action")),
    };
    extra.insert(0, json!(gid));
    app.rpc(&server, method, extra).await?;
    ok()
}

async fn bulk(State(app): State<App>, Query(t): Query<Target>, Path(action): Path<String>) -> Reply {
    let server = t.id(&app)?;
    let method = match action.as_str() {
        "pause-all" => "forcePauseAll",
        "resume-all" => "unpauseAll",
        "purge" => "purgeDownloadResult",
        _ => return Err(ApiError::bad("unknown action")),
    };
    app.rpc(&server, method, vec![]).await?;
    ok()
}

#[derive(Deserialize)]
struct Range { minutes: Option<i32> }

#[derive(Serialize, sqlx::FromRow)]
struct Sample { t: i64, down: i64, up: i64 }

async fn speed(State(app): State<App>, Query(t): Query<Target>, Query(r): Query<Range>) -> ApiResult<Json<Vec<Sample>>> {
    let minutes = r.minutes.unwrap_or(60).clamp(1, 10_080);
    let bucket = (minutes * 60 / 300).max(5);
    Ok(Json(sqlx::query_as(
        "SELECT (floor(extract(epoch FROM at) / $2) * $2)::bigint AS t,
                avg(down)::bigint AS down, avg(up)::bigint AS up
         FROM speed_samples WHERE server = $3 AND at > now() - make_interval(mins => $1)
         GROUP BY 1 ORDER BY 1")
        .bind(minutes).bind(bucket).bind(t.id(&app)?).fetch_all(&app.db).await?))
}

/// The whole recorded life of one download, averaged down to about 300 points.
async fn download_speed(State(app): State<App>, Path(gid): Path<String>) -> ApiResult<Json<Vec<Sample>>> {
    Ok(Json(sqlx::query_as(
        "WITH span AS (SELECT greatest(2, ceil(extract(epoch FROM max(at) - min(at)) / 300))::float8 AS step
                       FROM download_samples WHERE gid = $1)
         SELECT (floor(extract(epoch FROM at) / step) * step)::bigint AS t,
                avg(down)::bigint AS down, avg(up)::bigint AS up
         FROM download_samples, span WHERE gid = $1 GROUP BY 1 ORDER BY 1")
        .bind(gid).fetch_all(&app.db).await?))
}

#[derive(Deserialize)]
struct Search { #[serde(default)] q: String, #[serde(default)] page: i64 }

#[derive(Serialize, sqlx::FromRow)]
struct History {
    gid: String, name: String, uris: Vec<String>, dir: String, status: String,
    total: i64, completed: i64, error: String, created_at: DateTime<Utc>, finished_at: Option<DateTime<Utc>>,
}

async fn history(State(app): State<App>, Query(t): Query<Target>, Query(s): Query<Search>) -> ApiResult<Json<Vec<History>>> {
    Ok(Json(sqlx::query_as(
        "SELECT gid,name,uris,dir,status,total,completed,error,created_at,finished_at FROM downloads
         WHERE server = $3 AND ($1 = '' OR strpos(lower(name), lower($1)) > 0)
         ORDER BY updated_at DESC LIMIT 50 OFFSET $2")
        .bind(s.q).bind(s.page.clamp(0, 1_000_000) * 50).bind(t.id(&app)?).fetch_all(&app.db).await?))
}

async fn clear_history(State(app): State<App>, Query(t): Query<Target>) -> Reply {
    let server = t.id(&app)?;
    // Purge aria2's results first, otherwise the monitor would record them again.
    app.rpc(&server, "purgeDownloadResult", vec![]).await?;
    sqlx::query("DELETE FROM downloads WHERE server = $1 AND status IN ('complete','error','removed','lost')").bind(&server).execute(&app.db).await?;
    ok()
}

#[derive(Serialize, sqlx::FromRow)]
struct Schedule {
    id: i64, name: String, uris: Vec<String>, run_at: DateTime<Utc>, repeat_secs: Option<i64>,
    enabled: bool, last_run: Option<DateTime<Utc>>, last_error: String,
}

async fn schedules(State(app): State<App>, Query(t): Query<Target>) -> ApiResult<Json<Vec<Schedule>>> {
    Ok(Json(sqlx::query_as(
        "SELECT id,name,uris,run_at,repeat_secs,enabled,last_run,last_error FROM schedules WHERE server = $1 ORDER BY enabled DESC, run_at")
        .bind(t.id(&app)?).fetch_all(&app.db).await?))
}

#[derive(Deserialize)]
struct NewSchedule {
    name: String, uris: Vec<String>, run_at: DateTime<Utc>, repeat_secs: Option<i64>,
    #[serde(default)] options: Map<String, Value>,
}

async fn add_schedule(State(app): State<App>, Query(t): Query<Target>, Json(s): Json<NewSchedule>) -> Reply {
    let server = t.id(&app)?;
    check_options(&s.options)?;
    let uris = check_uris(&s.uris)?;
    if s.repeat_secs.is_some_and(|r| r < 60) { return Err(ApiError::bad("repeat must be at least 60 seconds")); }
    sqlx::query("INSERT INTO schedules (name,uris,options,run_at,repeat_secs,server) VALUES ($1,$2,$3,$4,$5,$6)")
        .bind(if s.name.trim().is_empty() { "Untitled" } else { s.name.trim() })
        .bind(uris).bind(sqlx::types::Json(s.options)).bind(s.run_at).bind(s.repeat_secs).bind(server)
        .execute(&app.db).await?;
    ok()
}

async fn delete_schedule(State(app): State<App>, Path(id): Path<i64>) -> Reply {
    sqlx::query("DELETE FROM schedules WHERE id=$1").bind(id).execute(&app.db).await?;
    ok()
}

async fn get_settings(State(app): State<App>) -> Json<Settings> { Json(app.cfg().masked()) }

async fn commit(app: &App, mut s: Settings) -> Reply {
    let old = app.cfg();
    s.restore_secrets(&old).map_err(ApiError::bad)?;
    s.normalize();
    s.validate().map_err(ApiError::bad)?;
    app.save_settings(&s).await?;
    let mut warnings = Vec::new();
    match app.apply_aria2_options().await {
        Ok(skipped) if skipped.is_empty() => {}
        Ok(skipped) => warnings.push(format!("saved, but these need ARIA2_MANAGED=true (or an aria2 restart with them): {}", skipped.join(", "))),
        // Managed aria2 refused the configuration: roll back so it stays runnable.
        Err(e) if app.daemon.managed => {
            app.save_settings(&old).await?;
            return Err(ApiError::bad(format!("not applied: {e:#}")));
        }
        Err(e) => warnings.push(format!("saved, but {}: {e:#}", s.default_name)),
    }
    for server in &s.servers {
        match app.apply_server_options(&server.id).await {
            Ok(skipped) if skipped.is_empty() => {}
            Ok(skipped) => warnings.push(format!("{}: set at its aria2c startup: {}", server.name, skipped.join(", "))),
            Err(e) => warnings.push(format!("saved, but {}: {e:#}", server.name)),
        }
    }
    let warning = (!warnings.is_empty()).then(|| warnings.join("; "));
    Ok(Json(json!({ "ok": true, "warning": warning })))
}

async fn put_settings(State(app): State<App>, Json(s): Json<Settings>) -> Reply { commit(&app, s).await }

async fn get_options(State(app): State<App>, Query(t): Query<Target>) -> Reply {
    let server = t.id(&app)?;
    let hooks = std::env::var("ARIA2_ALLOW_HOOKS").is_ok_and(|v| v == "true");
    let current = app.rpc(&server, "getGlobalOption", vec![]).await.unwrap_or_default();
    let stored = app.cfg().masked().options_of(&server).cloned().unwrap_or_default();
    let options: Vec<Value> = daemon::CATALOG.iter().map(|o| {
        let mut v = json!(o);
        let secret = o.name.ends_with("passwd") || o.name == "rpc-secret";
        v["current"] = if secret { json!("") } else { current[&o.name].clone() };
        v["value"] = json!(stored.get(&o.name));
        v["locked"] = json!(daemon::locked(&o.name, hooks));
        v
    }).collect();
    Ok(Json(json!({ "managed": app.daemon.managed && server == DEFAULT, "options": options })))
}

#[derive(Deserialize)]
struct Options { options: std::collections::BTreeMap<String, String> }

async fn put_options(State(app): State<App>, Query(t): Query<Target>, Json(o): Json<Options>) -> Reply {
    let server = t.id(&app)?;
    let mut s = (*app.cfg()).clone();
    match s.servers.iter_mut().find(|x| x.id == server) {
        Some(extra) => extra.options = o.options,
        None => s.aria2_options = o.options,
    }
    commit(&app, s).await
}

#[derive(Serialize, sqlx::FromRow)]
struct Log { at: DateTime<Utc>, event: String, channel: String, message: String, ok: bool, error: String }

async fn notifications(State(app): State<App>) -> ApiResult<Json<Vec<Log>>> {
    Ok(Json(sqlx::query_as("SELECT at,event,channel,message,ok,error FROM notification_log ORDER BY id DESC LIMIT 50")
        .fetch_all(&app.db).await?))
}

/// Tests the values currently in the form, saved or not.
async fn test_channel(State(app): State<App>, Path(channel): Path<String>, Json(mut s): Json<Settings>) -> Reply {
    if !notify::CHANNELS.contains(&channel.as_str()) { return Err(ApiError::bad("unknown channel")); }
    s.restore_secrets(&app.cfg()).map_err(ApiError::bad)?;
    s.normalize();
    notify::send(&s, &channel, "test", "Test notification from AriaDeck").await?;
    ok()
}

async fn password(State(app): State<App>, Extension(user): Extension<User>, Json(p): Json<auth::Password>) -> Reply {
    auth::change_password(&app, user, p).await?;
    ok()
}

