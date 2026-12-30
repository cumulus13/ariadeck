//! aria2's option catalogue, and (optionally) supervision of a local aria2c so that
//! every option, including startup-only ones, can be changed from the web UI.
use crate::state::App;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{collections::BTreeMap, path::PathBuf, sync::LazyLock, time::Duration};
use tokio::{process::{Child, Command}, sync::Mutex};

#[derive(Serialize, Deserialize, Clone)]
pub struct Opt {
    pub name: String,
    pub category: String,
    pub default: String,
    pub choices: Vec<String>,
    pub help: String,
    /// Accepted by `changeGlobalOption` without a restart.
    pub live: bool,
}

/// Generated from `aria2c --help=#all` (1.37.0).
pub static CATALOG: LazyLock<Vec<Opt>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../assets/aria2-options.json")).expect("bundled catalogue is valid")
});

pub fn find(name: &str) -> Option<&'static Opt> { CATALOG.iter().find(|o| o.name == name) }

pub fn locked(name: &str, allow_hooks: bool) -> Option<&'static str> {
    match name {
        "rpc-secret" | "rpc-listen-port" | "enable-rpc" => Some("set through the RPC URL and secret in Settings"),
        "conf-path" | "no-conf" | "daemon" | "stop" | "stop-with-process" => Some("controlled by AriaDeck"),
        _ if name.starts_with("on-") && !allow_hooks => Some("runs programs; start AriaDeck with ARIA2_ALLOW_HOOKS=true"),
        _ => None,
    }
}

#[derive(Default)]
struct Running {
    child: Option<Child>,
    options: BTreeMap<String, String>,
    conn: (String, String),
}

pub struct Daemon {
    pub managed: bool,
    bin: String,
    dir: PathBuf,
    running: Mutex<Running>,
}

impl Daemon {
    pub fn from_env() -> Result<Self> {
        let var = |k: &str, d: &str| std::env::var(k).ok().filter(|v| !v.is_empty()).unwrap_or_else(|| d.into());
        let managed = var("ARIA2_MANAGED", "false") == "true";
        let dir = PathBuf::from(var("ARIADECK_DATA", "ariadeck-data"));
        if managed {
            std::fs::create_dir_all(&dir).context("creating ARIADECK_DATA")?;
        }
        let dir = if managed { std::path::absolute(dir)? } else { dir };
        Ok(Self { managed, bin: var("ARIA2_BIN", "aria2c"), dir, running: Mutex::default() })
    }

    /// Bring aria2 in line with the settings. Returns options that could not be applied.
    pub async fn sync(&self, app: &App) -> Result<Vec<String>> {
        let s = app.cfg();
        let want = s.aria2_options.clone();
        let conn = (s.rpc_url.clone(), s.rpc_secret.clone());
        let mut run = self.running.lock().await;
        let removed: Vec<String> = run.options.keys().filter(|k| !want.contains_key(*k)).cloned().collect();

        if !self.managed {
            let mut live: BTreeMap<_, _> = want.iter().filter(|(k, _)| find(k).is_some_and(|o| o.live))
                .map(|(k, v)| (k.clone(), v.clone())).collect();
            // Removed entries go back to aria2's documented default.
            for k in &removed {
                if let Some(o) = find(k).filter(|o| o.live && !o.default.is_empty()) {
                    live.insert(k.clone(), o.default.clone());
                }
            }
            if !live.is_empty() { app.rpc(crate::settings::DEFAULT, "changeGlobalOption", vec![json!(live)]).await?; }
            run.options = want.clone();
            return Ok(want.keys().filter(|k| find(k).is_some_and(|o| !o.live)).cloned().collect());
        }

        let alive = run.child.as_mut().is_some_and(|c| matches!(c.try_wait(), Ok(None)));
        let changed: BTreeMap<_, _> = want.iter().filter(|(k, v)| run.options.get(*k) != Some(*v))
            .map(|(k, v)| (k.clone(), v.clone())).collect();
        if alive && run.conn == conn && removed.is_empty()
            && changed.keys().all(|k| find(k).is_some_and(|o| o.live))
        {
            if !changed.is_empty() {
                app.rpc(crate::settings::DEFAULT, "changeGlobalOption", vec![json!(changed)]).await?;
                self.write_conf(&want, &conn)?;
                run.options = want;
            }
            return Ok(vec![]);
        }

        let previous = (run.options.clone(), run.conn.clone());
        self.stop_locked(app, &mut run).await;
        if let Err(e) = self.start_locked(app, &mut run, want, conn).await {
            // Keep downloads going with the last configuration that worked.
            if !previous.1 .0.is_empty() {
                if let Err(again) = self.start_locked(app, &mut run, previous.0, previous.1).await {
                    tracing::error!("could not restore aria2: {again:#}");
                }
            }
            return Err(e);
        }
        Ok(vec![])
    }

    fn write_conf(&self, options: &BTreeMap<String, String>, conn: &(String, String)) -> Result<PathBuf> {
        let url = reqwest::Url::parse(&conn.0).context("invalid RPC URL")?;
        let session = self.dir.join("aria2.session");
        std::fs::OpenOptions::new().create(true).append(true).open(&session)?;
        let session = session.display().to_string();
        let mut all: BTreeMap<String, String> = [("input-file", session.clone()), ("save-session", session),
            ("save-session-interval", "30".into())].map(|(k, v)| (k.to_string(), v)).into();
        all.extend(options.clone());
        all.insert("enable-rpc".into(), "true".into());
        all.insert("rpc-listen-port".into(), url.port_or_known_default().unwrap_or(6800).to_string());
        if !conn.1.is_empty() { all.insert("rpc-secret".into(), conn.1.clone()); }
        let path = self.dir.join("aria2.conf");
        let text: String = all.iter().map(|(k, v)| format!("{k}={v}\n")).collect();
        std::fs::write(&path, text)?;
        #[cfg(unix)]
        std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
        Ok(path)
    }

    async fn start_locked(&self, app: &App, run: &mut Running, options: BTreeMap<String, String>, conn: (String, String)) -> Result<()> {
        // Refuse to take over a port where a foreign aria2 already answers.
        if app.aria2.call(&conn.0, &conn.1, "getVersion", vec![]).await.is_ok() {
            bail!("another aria2 is already listening at {}; stop it or change the RPC URL", conn.0);
        }
        let conf = self.write_conf(&options, &conn)?;
        let log_path = self.dir.join("aria2-console.log");
        let log = std::fs::File::create(&log_path)?;
        let mut child = Command::new(&self.bin)
            .arg(format!("--conf-path={}", conf.display()))
            .arg(format!("--stop-with-process={}", std::process::id()))
            .stdin(std::process::Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log)
            .kill_on_drop(true)
            .spawn()
            .with_context(|| format!("cannot start '{}'", self.bin))?;
        for _ in 0..40 {
            tokio::time::sleep(Duration::from_millis(200)).await;
            if child.try_wait()?.is_some() { break; }
            if app.aria2.call(&conn.0, &conn.1, "getVersion", vec![]).await.is_ok() {
                *run = Running { child: Some(child), options, conn };
                return Ok(());
            }
        }
        let _ = child.kill().await;
        let output = std::fs::read_to_string(&log_path).unwrap_or_default();
        let tail: Vec<&str> = output.lines().filter(|l| !l.trim().is_empty()).take(6).collect();
        bail!("aria2c did not start: {}", tail.join(" | "))
    }

    async fn stop_locked(&self, app: &App, run: &mut Running) {
        let Some(mut child) = run.child.take() else { return };
        let (url, secret) = &run.conn;
        let _ = app.aria2.call(url, secret, "saveSession", vec![]).await;
        let _ = app.aria2.call(url, secret, "shutdown", vec![]).await;
        if tokio::time::timeout(Duration::from_secs(12), child.wait()).await.is_err() {
            let _ = child.kill().await;
        }
    }

    pub async fn stop(&self, app: &App) {
        let mut run = self.running.lock().await;
        self.stop_locked(app, &mut run).await;
    }
}

/// Start the managed aria2c and restart it if it dies.
pub async fn supervise(app: App) {
    let mut last = String::new();
    loop {
        if app.daemon.managed {
            let error = app.daemon.sync(&app).await.err().map(|e| format!("{e:#}")).unwrap_or_default();
            if !error.is_empty() && error != last { tracing::error!("{error}"); }
            last = error;
        }
        tokio::time::sleep(Duration::from_secs(3)).await;
    }
}

/// Parse an existing aria2.conf, keeping only options AriaDeck may manage.
pub fn parse_conf(text: &str, allow_hooks: bool) -> BTreeMap<String, String> {
    text.lines().map(str::trim).filter(|l| !l.starts_with('#'))
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .filter(|(k, _)| find(k).is_some() && locked(k, allow_hooks).is_none())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogue_is_complete_and_conf_import_filters() {
        assert!(CATALOG.len() > 190);
        let got = parse_conf("# c\nsplit = 4\nrpc-secret=x\non-download-complete=/bin/sh\nbogus=1\n", false);
        assert_eq!(got.into_iter().collect::<Vec<_>>(), vec![("split".to_string(), "4".to_string())]);
    }
}
