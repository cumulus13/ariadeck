use crate::{aria2::Aria2, settings::Settings};
use anyhow::Result;
use serde_json::{json, Value};
use sqlx::{postgres::PgListener, types::Json, PgPool};
use std::{collections::HashMap, sync::Arc, time::Instant};
use tokio::sync::{broadcast, watch, Mutex};

pub struct Inner {
    pub db: PgPool,
    pub aria2: Aria2,
    pub daemon: crate::daemon::Daemon,
    pub settings: watch::Sender<Arc<Settings>>,
    /// Server-sent events: snapshots, toasts and settings reloads.
    pub events: broadcast::Sender<Value>,
    pub login_failures: Mutex<HashMap<String, (u32, Instant)>>,
    pub secure_cookie: bool,
}
pub type App = Arc<Inner>;

impl Inner {
    pub fn cfg(&self) -> Arc<Settings> { self.settings.borrow().clone() }

    pub async fn rpc(&self, server: &str, method: &str, params: Vec<Value>) -> Result<Value> {
        let s = self.cfg();
        let (url, secret) = s.connection(server).ok_or_else(|| anyhow::anyhow!("that aria2 server was removed"))?;
        self.aria2.call(url, secret, method, params).await
    }

    /// Push an extra server's stored options; the primary one goes through the daemon.
    pub async fn apply_server_options(self: &Arc<Self>, server: &str) -> Result<Vec<String>> {
        if server == crate::settings::DEFAULT { return self.apply_aria2_options().await; }
        let s = self.cfg();
        let Some(options) = s.options_of(server) else { return Ok(vec![]) };
        let (live, skipped): (std::collections::BTreeMap<_, _>, std::collections::BTreeMap<_, _>) =
            options.iter().partition(|(k, _)| crate::daemon::find(k).is_some_and(|o| o.live));
        if !live.is_empty() { self.rpc(server, "changeGlobalOption", vec![json!(live)]).await?; }
        Ok(skipped.keys().map(|k| k.to_string()).collect())
    }

    pub async fn apply_aria2_options(self: &Arc<Self>) -> Result<Vec<String>> {
        self.daemon.sync(self).await
    }

    pub async fn save_settings(&self, s: &Settings) -> sqlx::Result<()> {
        sqlx::query("INSERT INTO app_settings (id, data) VALUES (1, $1)
                     ON CONFLICT (id) DO UPDATE SET data = EXCLUDED.data")
            .bind(Json(s)).execute(&self.db).await?;
        self.settings.send_replace(Arc::new(s.clone()));
        Ok(())
    }
}

pub async fn load_settings(db: &PgPool) -> Result<Option<Settings>> {
    let row: Option<(Json<Settings>,)> =
        sqlx::query_as("SELECT data FROM app_settings WHERE id = 1").fetch_optional(db).await?;
    Ok(row.map(|r| r.0 .0))
}

/// Reload whenever the row changes, including edits made directly in PostgreSQL.
pub async fn watch_settings(app: App) {
    loop {
        let res: Result<()> = async {
            let mut listener = PgListener::connect_with(&app.db).await?;
            listener.listen("settings_changed").await?;
            loop {
                if let Some(s) = load_settings(&app.db).await? {
                    match s.validate() {
                        Ok(()) => {
                            app.settings.send_replace(Arc::new(s));
                            for (server, name) in app.cfg().server_list() {
                                if let Err(e) = app.apply_server_options(&server).await {
                                    tracing::warn!("applying options to {name}: {e:#}");
                                }
                            }
                            let _ = app.events.send(json!({ "type": "settings" }));
                        }
                        Err(e) => tracing::warn!("ignoring invalid settings from database: {e}"),
                    }
                }
                listener.recv().await?;
            }
        }
        .await;
        if let Err(e) = res {
            tracing::warn!("settings listener restarting: {e:#}");
        }
        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
    }
}
