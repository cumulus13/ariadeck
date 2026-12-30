//! Typed access to the AriaDeck HTTP API. The session cookie is kept in a private file.
use anyhow::{anyhow, bail, Context, Result};
use reqwest::{header, Method, StatusCode};
use serde_json::{json, Value};
use std::{path::PathBuf, time::Duration};

#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    pub base: String,
    /// Selected server id.
    pub server: String,
    cookie: String,
}

pub fn config_path() -> PathBuf {
    let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    var("ARIADECK_CLI_CONFIG").unwrap_or_else(|| {
        var("APPDATA")
            .or_else(|| var("XDG_CONFIG_HOME"))
            .or_else(|| var("HOME").map(|h| h.join(".config")))
            .unwrap_or_else(|| PathBuf::from("."))
            .join("ariadeck")
            .join("cli.json")
    })
}

fn saved() -> Value {
    std::fs::read_to_string(config_path()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

impl Client {
    pub fn new(url: Option<String>) -> Result<Self> {
        let file = saved();
        let base = url
            .or_else(|| file["url"].as_str().map(str::to_string))
            .unwrap_or_else(|| "http://127.0.0.1:8210".into());
        let base = base.trim_end_matches('/').to_string();
        // Never send a saved session to a different server.
        let cookie = if file["url"].as_str() == Some(&base) { file["cookie"].as_str().unwrap_or("").into() } else { String::new() };
        let http = reqwest::Client::builder().connect_timeout(Duration::from_secs(10)).build()?;
        Ok(Self { http, base, cookie, server: "default".into() })
    }

    pub fn signed_in(&self) -> bool { !self.cookie.is_empty() }

    fn request(&self, method: Method, path: &str) -> reqwest::RequestBuilder {
        let join = if path.contains('?') { '&' } else { '?' };
        self.http.request(method, format!("{}/api{path}{join}server={}", self.base, self.server))
            .header("X-AriaDeck", "1")
            .header(header::COOKIE, &self.cookie)
    }

    pub async fn call(&self, method: Method, path: &str, body: Option<Value>) -> Result<Value> {
        let mut req = self.request(method, path).timeout(Duration::from_secs(60));
        if let Some(b) = body { req = req.json(&b); }
        let res = req.send().await.with_context(|| format!("cannot reach {}", self.base))?;
        let status = res.status();
        let data: Value = res.json().await.unwrap_or_default();
        if status == StatusCode::UNAUTHORIZED && !path.starts_with("/login") {
            bail!("not signed in: run `ariadeck-cli login`");
        }
        if !status.is_success() {
            bail!("{}", data["error"].as_str().map(str::to_string).unwrap_or_else(|| status.to_string()));
        }
        Ok(data)
    }

    pub async fn get(&self, path: &str) -> Result<Value> { self.call(Method::GET, path, None).await }
    pub async fn post(&self, path: &str, body: Value) -> Result<Value> { self.call(Method::POST, path, Some(body)).await }
    pub async fn put(&self, path: &str, body: Value) -> Result<Value> { self.call(Method::PUT, path, Some(body)).await }
    pub async fn delete(&self, path: &str) -> Result<Value> { self.call(Method::DELETE, path, None).await }

    pub async fn login(&mut self, username: &str, password: &str) -> Result<()> {
        let res = self.request(Method::POST, "/login").json(&json!({ "username": username, "password": password }))
            .timeout(Duration::from_secs(30))
            .send().await.with_context(|| format!("cannot reach {}", self.base))?;
        if !res.status().is_success() {
            let data: Value = res.json().await.unwrap_or_default();
            bail!("{}", data["error"].as_str().unwrap_or("sign in failed"));
        }
        self.cookie = res.headers().get(header::SET_COOKIE)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(';').next())
            .ok_or_else(|| anyhow!("the server sent no session"))?
            .to_string();
        self.store()
    }

    fn store(&self) -> Result<()> {
        let path = config_path();
        if let Some(dir) = path.parent() { std::fs::create_dir_all(dir)?; }
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        std::io::Write::write_all(&mut options.open(&path)?, json!({ "url": self.base, "cookie": self.cookie }).to_string().as_bytes())?;
        Ok(())
    }

    pub async fn logout(&mut self) -> Result<()> {
        let result = self.post("/logout", json!({})).await;
        self.cookie.clear();
        self.store()?;
        result.map(drop)
    }

    /// Follow the server-sent event stream, handing each JSON message to `on`.
    pub async fn events(&self, mut on: impl FnMut(Value) -> bool) -> Result<()> {
        let mut res = self.request(Method::GET, "/events").send().await?.error_for_status()?;
        let mut buffer: Vec<u8> = Vec::new();
        while let Some(chunk) = res.chunk().await? {
            buffer.extend_from_slice(&chunk);
            while let Some(end) = buffer.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = buffer.drain(..=end).collect();
                let Some(data) = line.strip_prefix(b"data:") else { continue };
                if let Ok(value) = serde_json::from_slice::<Value>(data) {
                    // Snapshots of other servers are not ours to show.
                    if value["type"] == "snapshot" && value["server"] != self.server.as_str() { continue; }
                    if !on(value) { return Ok(()); }
                }
            }
        }
        bail!("event stream closed")
    }

    /// Resolve a full GID or a unique prefix of one, searching live downloads then history.
    pub async fn resolve(&self, prefix: &str) -> Result<String> {
        if prefix.len() == 16 { return Ok(prefix.into()); }
        let mut found: Vec<String> = Vec::new();
        for item in self.snapshot().await?["items"].as_array().into_iter().flatten() {
            if let Some(g) = item["gid"].as_str().filter(|g| g.starts_with(prefix)) { found.push(g.into()); }
        }
        if found.is_empty() {
            for item in self.get("/history").await?.as_array().into_iter().flatten() {
                if let Some(g) = item["gid"].as_str().filter(|g| g.starts_with(prefix)) { found.push(g.into()); }
            }
        }
        match found.as_slice() {
            [one] => Ok(one.clone()),
            [] => bail!("no download matches '{prefix}'"),
            _ => bail!("'{prefix}' matches several downloads"),
        }
    }

    /// (id, name) of every server AriaDeck knows.
    pub async fn servers(&self) -> Result<Vec<(String, String)>> {
        let s = self.get("/settings").await?;
        let mut out = vec![("default".to_string(), text(&s["default_name"]))];
        out.extend(s["servers"].as_array().into_iter().flatten().map(|x| (text(&x["id"]), text(&x["name"]))));
        Ok(out)
    }

    pub async fn choose(&mut self, name: &str) -> Result<()> {
        let all = self.servers().await?;
        let found = all.iter().find(|s| s.0 == name || s.1.eq_ignore_ascii_case(name))
            .ok_or_else(|| anyhow!("no server '{name}'; known: {}", all.iter().map(|s| s.1.as_str()).collect::<Vec<_>>().join(", ")))?;
        self.server = found.0.clone();
        Ok(())
    }

    pub async fn snapshot(&self) -> Result<Value> {
        let mut out = None;
        tokio::time::timeout(Duration::from_secs(20), self.events(|v| {
            if v["type"] == "snapshot" { out = Some(v); false } else { true }
        })).await.context("no update from the server")??;
        let snap = out.ok_or_else(|| anyhow!("no update from the server"))?;
        if snap["connected"] != true { bail!("aria2 is offline: {}", snap["error"].as_str().unwrap_or("")); }
        Ok(snap)
    }
}

pub fn num(v: &Value) -> u64 { v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok())).unwrap_or(0) }
pub fn text(v: &Value) -> String {
    match v { Value::String(s) => s.clone(), Value::Null => String::new(), other => other.to_string() }
}
pub fn size(n: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let (mut value, mut unit) = (n as f64, 0);
    while value >= 1024.0 && unit < 4 { value /= 1024.0; unit += 1; }
    if unit == 0 { format!("{n} B") } else { format!("{value:.1} {}", UNITS[unit]) }
}
pub fn percent(d: &Value) -> f64 {
    let total = num(d.get("totalLength").unwrap_or(&d["total"]));
    let done = num(d.get("completedLength").unwrap_or(&d["completed"]));
    if total == 0 { 0.0 } else { done as f64 * 100.0 / total as f64 }
}
/// Strip control characters so remote file names cannot inject terminal escapes.
pub fn clean(s: &str) -> String { s.chars().filter(|c| !c.is_control()).collect() }
