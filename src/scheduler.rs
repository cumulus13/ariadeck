//! Timed downloads and weekly bandwidth windows.
use crate::{notify, state::App};
use anyhow::Result;
use chrono::Utc;
use serde_json::{json, Value};
use sqlx::types::Json;
use std::{collections::BTreeSet, time::Duration};

async fn run_due(app: &App, server: &str) -> Result<()> {
    type Row = (i64, String, Vec<String>, Json<Value>);
    // Claim and advance in one statement so a job can never fire twice.
    // Missed repeats are skipped: the next run is always in the future.
    let due: Vec<Row> = sqlx::query_as(
        "UPDATE schedules SET last_run = now(), last_error = '',
           enabled = repeat_secs IS NOT NULL,
           run_at = CASE WHEN repeat_secs IS NULL THEN run_at ELSE
             run_at + make_interval(secs => (floor(extract(epoch FROM now() - run_at) / repeat_secs) + 1) * repeat_secs) END
         WHERE enabled AND run_at <= now() AND server = $1
         RETURNING id, name, uris, options")
        .bind(server).fetch_all(&app.db).await?;
    for (id, name, uris, options) in due {
        let mut error = String::new();
        // Each entry is a separate download, matching the Add dialog.
        for uri in &uris {
            if let Err(e) = app.rpc(server, "addUri", vec![json!([uri]), options.0.clone()]).await {
                error = format!("{e:#}");
            }
        }
        if error.is_empty() {
            notify::emit(app, "scheduled", format!("Schedule '{name}' added {} download(s)", uris.len()));
        } else {
            sqlx::query("UPDATE schedules SET last_error = $2 WHERE id = $1")
                .bind(id).bind(&error).execute(&app.db).await?;
            notify::emit(app, "schedule_error", format!("Schedule '{name}': {error}"));
        }
    }
    Ok(())
}

async fn apply_windows(app: &App, server: &str) -> Result<()> {
    let key = if server == crate::settings::DEFAULT { "window".to_string() } else { format!("window:{server}") };
    let cfg = app.cfg();
    let tz: chrono_tz::Tz = cfg.timezone.parse().unwrap_or(chrono_tz::UTC);
    let now = Utc::now().with_timezone(&tz);
    let active: Vec<_> = cfg.windows.iter().filter(|w| w.contains(now)).collect();

    let saved: Option<(Json<(BTreeSet<String>, Option<String>)>,)> =
        sqlx::query_as("SELECT value FROM app_state WHERE key = $1").bind(&key).fetch_optional(&app.db).await?;
    let (mut paused, limited) = saved.map(|r| r.0 .0).unwrap_or_default();
    let before = (paused.clone(), limited.clone());

    let limit = active.iter().find(|w| w.action == "limit").map(|w| w.limit.clone());
    let restore = limit.is_none() && limited.is_some();
    if limit.is_some() || restore {
        let base = cfg.options_of(server).and_then(|o| o.get("max-overall-download-limit")).cloned().unwrap_or_else(|| "0".into());
        let value = limit.clone().unwrap_or(base);
        app.rpc(server, "changeGlobalOption", vec![json!({ "max-overall-download-limit": value })]).await?;
    }

    if active.iter().any(|w| w.action == "pause") {
        for method in ["tellActive", "tellWaiting"] {
            let params = if method == "tellActive" { vec![json!(["gid", "status"])] }
                         else { vec![json!(0), json!(1000), json!(["gid", "status"])] };
            for d in app.rpc(server, method, params).await?.as_array().into_iter().flatten() {
                if d["status"] == "paused" { continue; }
                if let Some(gid) = d["gid"].as_str() {
                    if app.rpc(server, "forcePause", vec![json!(gid)]).await.is_ok() { paused.insert(gid.into()); }
                }
            }
        }
    } else {
        // Resume only what a window paused; downloads paused by hand stay paused.
        for gid in std::mem::take(&mut paused) {
            let _ = app.rpc(server, "unpause", vec![json!(gid)]).await;
        }
    }

    if (paused.clone(), limit.clone()) != before {
        sqlx::query("INSERT INTO app_state (key, value) VALUES ($2, $1)
                     ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value")
            .bind(Json((paused, limit))).bind(&key).execute(&app.db).await?;
    }
    Ok(())
}

pub async fn run(app: App) {
    let mut tick = tokio::time::interval(Duration::from_secs(3));
    loop {
        tick.tick().await;
        for (server, name) in app.cfg().server_list() {
            // Leave jobs unclaimed while their server is unreachable.
            if app.rpc(&server, "getVersion", vec![]).await.is_err() { continue; }
            if let Err(e) = run_due(&app, &server).await { tracing::warn!("schedules on {name}: {e:#}"); }
            if let Err(e) = apply_windows(&app, &server).await { tracing::warn!("bandwidth windows on {name}: {e:#}"); }
        }
    }
}
