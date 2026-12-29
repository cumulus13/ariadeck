//! Polls aria2, records history and speed samples, and turns state changes into events.
use crate::{notify, state::App};
use anyhow::Result;
use serde_json::{json, Value};
use std::{collections::HashMap, time::Duration};
use tokio::time::Instant;

const KEYS: [&str; 16] = ["gid", "status", "totalLength", "completedLength", "uploadLength", "downloadSpeed",
    "uploadSpeed", "connections", "numSeeders", "dir", "files", "bittorrent", "errorCode", "errorMessage",
    "followedBy", "infoHash"];

pub fn num(v: &Value) -> i64 { v.as_str().and_then(|s| s.parse().ok()).unwrap_or(0) }

pub fn name_of(d: &Value) -> String {
    if let Some(n) = d["bittorrent"]["info"]["name"].as_str() {
        return n.to_string();
    }
    let file = &d["files"][0];
    let path = file["path"].as_str().unwrap_or("");
    let source = if path.is_empty() { file["uris"][0]["uri"].as_str().unwrap_or("") } else { path };
    let source = source.split(['?', '#']).next().unwrap_or("");
    let base = source.rsplit(['/', '\\']).find(|s| !s.is_empty()).unwrap_or("");
    if base.is_empty() { d["gid"].as_str().unwrap_or("download").to_string() } else { base.to_string() }
}

fn uris_of(d: &Value) -> Vec<String> {
    let mut out: Vec<String> = d["files"][0]["uris"].as_array().into_iter().flatten()
        .filter_map(|u| u["uri"].as_str().map(str::to_string)).collect();
    out.sort();
    out.dedup();
    if out.is_empty() {
        if let Some(h) = d["infoHash"].as_str() { out.push(format!("magnet:?xt=urn:btih:{h}")); }
    }
    out
}

/// Events implied by moving from `old` (None = never seen) to `new`.
pub fn transitions(old: Option<&str>, new: &str) -> Vec<&'static str> {
    if old == Some(new) { return vec![]; }
    let mut out = Vec::new();
    if old.is_none() { out.push("added"); }
    match new {
        "active" => out.push(if old == Some("paused") { "resumed" } else { "started" }),
        "waiting" if old == Some("paused") => out.push("resumed"),
        "paused" => out.push("paused"),
        "complete" => out.push("complete"),
        "error" => out.push("error"),
        "removed" => out.push("removed"),
        _ => {}
    }
    out
}

pub async fn snapshot(app: &App) -> Result<Value> {
    let keys = json!(KEYS);
    let (active, waiting, stopped, stat) = tokio::try_join!(
        app.rpc("tellActive", vec![keys.clone()]),
        app.rpc("tellWaiting", vec![json!(0), json!(1000), keys.clone()]),
        app.rpc("tellStopped", vec![json!(0), json!(1000), keys.clone()]),
        app.rpc("getGlobalStat", vec![]),
    )?;
    let mut items = Vec::new();
    for list in [active, waiting, stopped] {
        for mut d in list.as_array().cloned().unwrap_or_default() {
            d["name"] = json!(name_of(&d));
            items.push(d);
        }
    }
    Ok(json!({ "type": "snapshot", "connected": true, "stat": stat, "items": items }))
}

async fn record(app: &App, d: &Value, status: &str) -> sqlx::Result<()> {
    let finished = matches!(status, "complete" | "error" | "removed");
    sqlx::query(
        "INSERT INTO downloads (gid,name,uris,dir,status,total,completed,uploaded,error,finished_at)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9, CASE WHEN $10 THEN now() END)
         ON CONFLICT (gid) DO UPDATE SET name=$2, uris=$3, dir=$4, status=$5, total=$6, completed=$7,
           uploaded=$8, error=$9, updated_at=now(),
           finished_at = CASE WHEN $10 THEN COALESCE(downloads.finished_at, now()) END")
        .bind(d["gid"].as_str().unwrap_or_default())
        .bind(name_of(d)).bind(uris_of(d)).bind(d["dir"].as_str().unwrap_or_default()).bind(status)
        .bind(num(&d["totalLength"])).bind(num(&d["completedLength"])).bind(num(&d["uploadLength"]))
        .bind(d["errorMessage"].as_str().unwrap_or_default()).bind(finished)
        .execute(&app.db).await?;
    Ok(())
}

pub async fn run(app: App) {
    let mut known: HashMap<String, (String, i64)> = loop {
        let rows: sqlx::Result<Vec<(String, String, i64)>> =
            sqlx::query_as("SELECT gid, status, completed FROM downloads").fetch_all(&app.db).await;
        match rows {
            Ok(r) => break r.into_iter().map(|(g, s, c)| (g, (s, c))).collect(),
            Err(e) => tracing::warn!("loading history: {e}"),
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    };
    let mut connected: Option<bool> = None;
    let mut last_sample = Instant::now();
    let mut last_prune: Option<Instant> = None;

    loop {
        let cfg = app.cfg();
        match snapshot(&app).await {
            Ok(snap) => {
                if connected != Some(true) {
                    // Unfinished rows that aria2 no longer knows (restarted without a session) are stale.
                    let ids: Vec<String> = snap["items"].as_array().into_iter().flatten()
                        .filter_map(|d| d["gid"].as_str().map(str::to_string)).collect();
                    if let Err(e) = sqlx::query("UPDATE downloads SET status='lost', updated_at=now()
                            WHERE status IN ('active','waiting','paused') AND NOT (gid = ANY($1))")
                        .bind(ids).execute(&app.db).await { tracing::warn!("marking stale rows: {e}"); }
                    if connected == Some(false) { notify::emit(&app, "aria2_up", "Connection to aria2 restored".into()); }
                    if let Err(e) = app.apply_aria2_options().await { tracing::warn!("applying options: {e:#}"); }
                    connected = Some(true);
                }
                for d in snap["items"].as_array().into_iter().flatten() {
                    let (Some(gid), Some(status)) = (d["gid"].as_str(), d["status"].as_str()) else { continue };
                    let completed = num(&d["completedLength"]);
                    let old = known.get(gid).cloned();
                    if old.as_ref().is_some_and(|(s, c)| s == status && *c == completed) { continue; }
                    if let Err(e) = record(&app, d, status).await {
                        tracing::warn!("recording {gid}: {e}");
                        continue; // retried on the next tick
                    }
                    for event in transitions(old.as_ref().map(|o| o.0.as_str()), status) {
                        let mut msg = name_of(d);
                        if event == "error" {
                            msg = format!("{msg}: {}", d["errorMessage"].as_str().unwrap_or("unknown error"));
                        }
                        notify::emit(&app, event, msg);
                    }
                    known.insert(gid.to_string(), (status.to_string(), completed));
                }
                if last_sample.elapsed() >= Duration::from_secs(5) {
                    last_sample = Instant::now();
                    let _ = sqlx::query("INSERT INTO speed_samples (down, up) VALUES ($1,$2)")
                        .bind(num(&snap["stat"]["downloadSpeed"])).bind(num(&snap["stat"]["uploadSpeed"]))
                        .execute(&app.db).await;
                }
                // Every tick, so that even a download lasting a second or two gets a graph.
                for d in snap["items"].as_array().into_iter().flatten().filter(|d| d["status"] == "active") {
                    if let Err(e) = sqlx::query("INSERT INTO download_samples (gid, down, up) VALUES ($1,$2,$3)")
                        .bind(d["gid"].as_str().unwrap_or_default())
                        .bind(num(&d["downloadSpeed"])).bind(num(&d["uploadSpeed"]))
                        .execute(&app.db).await { tracing::warn!("recording speed: {e}"); }
                }
                let _ = app.events.send(snap);
            }
            Err(e) => {
                if connected != Some(false) {
                    tracing::warn!("{e:#}");
                    notify::emit(&app, "aria2_down", format!("{e:#}"));
                    connected = Some(false);
                }
                let _ = app.events.send(json!({ "type": "snapshot", "connected": false, "error": format!("{e:#}"), "items": [] }));
            }
        }
        if last_prune.is_none_or(|t| t.elapsed() > Duration::from_secs(3600)) {
            last_prune = Some(Instant::now());
            let _ = sqlx::query("DELETE FROM speed_samples WHERE at < now() - make_interval(days => $1)")
                .bind(cfg.retention_days).execute(&app.db).await;
            let _ = sqlx::query("DELETE FROM download_samples WHERE at < now() - make_interval(days => $1)")
                .bind(cfg.retention_days).execute(&app.db).await;
            let _ = sqlx::query("DELETE FROM sessions WHERE expires_at < now()").execute(&app.db).await;
            let _ = sqlx::query("DELETE FROM notification_log WHERE at < now() - interval '30 days'").execute(&app.db).await;
        }
        tokio::time::sleep(Duration::from_millis(cfg.poll_ms)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_changes_map_to_events() {
        assert_eq!(transitions(None, "waiting"), vec!["added"]);
        assert_eq!(transitions(None, "complete"), vec!["added", "complete"]);
        assert_eq!(transitions(Some("waiting"), "active"), vec!["started"]);
        assert_eq!(transitions(Some("paused"), "waiting"), vec!["resumed"]);
        assert!(transitions(Some("active"), "active").is_empty());
    }

    #[test]
    fn names_fall_back_to_uri() {
        let d = json!({"gid":"a","files":[{"path":"","uris":[{"uri":"https://x.test/f.iso?sig=1"}]}]});
        assert_eq!(name_of(&d), "f.iso");
    }
}
