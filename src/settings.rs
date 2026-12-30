use chrono::{DateTime, Datelike, NaiveTime, Timelike};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const MASK: &str = "********";
pub const EVENTS: [&str; 11] = [
    "added", "started", "paused", "resumed", "complete", "error", "removed",
    "scheduled", "schedule_error", "aria2_down", "aria2_up",
];

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Display name of the primary server, configured by `rpc_url` / `rpc_secret` / `aria2_options`.
    pub default_name: String,
    /// Additional aria2 servers.
    pub servers: Vec<Server>,
    pub rpc_url: String,
    pub rpc_secret: String,
    /// aria2 global options, applied live with `aria2.changeGlobalOption`.
    pub aria2_options: BTreeMap<String, String>,
    pub timezone: String,
    pub poll_ms: u64,
    pub retention_days: i32,
    pub events: BTreeMap<String, bool>,
    pub gntp: Gntp,
    pub telegram: Telegram,
    pub email: Email,
    pub webhook: Webhook,
    pub ntfy: Ntfy,
    pub windows: Vec<Window>,
}

/// The primary server's id. Extra servers get a random id that survives renames.
pub const DEFAULT: &str = "default";

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Server {
    pub id: String,
    pub name: String,
    pub rpc_url: String,
    pub rpc_secret: String,
    pub options: BTreeMap<String, String>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Gntp {
    pub enabled: bool, pub host: String, pub port: u16, pub password: String,
    /// Custom icon (URL or file path); empty uses the built-in per-event icons.
    pub icon: String,
    /// auto | binary | dataurl | url | none
    pub icon_mode: String,
}
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Telegram { pub enabled: bool, pub bot_token: String, pub chat_id: String }
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Email {
    pub enabled: bool, pub host: String, pub port: u16, pub username: String,
    pub password: String, pub from: String, pub to: String,
}
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Webhook { pub enabled: bool, pub url: String }
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Ntfy { pub enabled: bool, pub url: String, pub token: String }

/// Weekly bandwidth window. `days` are 0=Monday .. 6=Sunday.
#[derive(Clone, Serialize, Deserialize)]
pub struct Window {
    pub name: String,
    pub days: Vec<u8>,
    pub start: String,
    pub end: String,
    /// "pause" or "limit"
    pub action: String,
    #[serde(default)]
    pub limit: String,
}

impl Default for Gntp {
    fn default() -> Self { Self { enabled: false, host: "127.0.0.1".into(), port: 23053, password: String::new(), icon: String::new(), icon_mode: "auto".into() } }
}
impl Default for Email {
    fn default() -> Self {
        Self { enabled: false, host: "smtp.gmail.com".into(), port: 587, username: String::new(),
               password: String::new(), from: String::new(), to: String::new() }
    }
}

impl Default for Settings {
    fn default() -> Self {
        let options = [
            ("max-concurrent-downloads", "1"), ("max-connection-per-server", "8"), ("split", "8"),
            ("min-split-size", "1M"), ("max-overall-download-limit", "0"),
            ("max-overall-upload-limit", "0"), ("continue", "true"),
        ];
        Self {
            default_name: "Default".into(),
            servers: Vec::new(),
            rpc_url: "http://127.0.0.1:6800/jsonrpc".into(),
            rpc_secret: String::new(),
            aria2_options: options.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            timezone: "Asia/Jakarta".into(),
            poll_ms: 1000,
            retention_days: 7,
            events: EVENTS.iter().map(|e| (e.to_string(), true)).collect(),
            gntp: Default::default(), telegram: Default::default(), email: Default::default(),
            webhook: Default::default(), ntfy: Default::default(), windows: Vec::new(),
        }
    }
}

fn is_secret_option(k: &str) -> bool { k.ends_with("passwd") || k == "rpc-secret" }

/// Per-download options that could run programs, write arbitrary files or cut off the RPC link.
pub fn option_allowed(key: &str) -> bool {
    const DENY: [&str; 9] = ["conf-path", "log", "daemon", "save-session", "input-file",
        "save-cookies", "load-cookies", "server-stat-of", "stop-with-process"];
    !key.is_empty()
        && key.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !key.starts_with("on-") && !key.starts_with("rpc-") && !DENY.contains(&key)
}

impl Settings {
    fn secrets(&mut self) -> [&mut String; 6] {
        [&mut self.rpc_secret, &mut self.gntp.password, &mut self.telegram.bot_token,
         &mut self.email.password, &mut self.ntfy.token, &mut self.webhook.url]
    }

    /// Every configured server: (id, name).
    pub fn server_list(&self) -> Vec<(String, String)> {
        std::iter::once((DEFAULT.to_string(), self.default_name.clone()))
            .chain(self.servers.iter().map(|s| (s.id.clone(), s.name.clone())))
            .collect()
    }

    /// (rpc_url, rpc_secret) of a server.
    pub fn connection(&self, id: &str) -> Option<(&str, &str)> {
        if id == DEFAULT { return Some((&self.rpc_url, &self.rpc_secret)); }
        self.servers.iter().find(|s| s.id == id).map(|s| (s.rpc_url.as_str(), s.rpc_secret.as_str()))
    }

    pub fn options_of(&self, id: &str) -> Option<&BTreeMap<String, String>> {
        if id == DEFAULT { return Some(&self.aria2_options); }
        self.servers.iter().find(|s| s.id == id).map(|s| &s.options)
    }

    pub fn server_name(&self, id: &str) -> String {
        self.server_list().into_iter().find(|s| s.0 == id).map_or_else(|| id.to_string(), |s| s.1)
    }

    pub fn masked(&self) -> Self {
        let mut c = self.clone();
        for s in c.secrets() {
            if !s.is_empty() { *s = MASK.into(); }
        }
        for server in c.servers.iter_mut() {
            if !server.rpc_secret.is_empty() { server.rpc_secret = MASK.into(); }
        }
        for (k, v) in c.aria2_options.iter_mut().chain(c.servers.iter_mut().flat_map(|s| s.options.iter_mut())) {
            if is_secret_option(k) && !v.is_empty() { *v = MASK.into(); }
        }
        c
    }

    /// Replace masked placeholders with the previously stored values.
    pub fn restore_secrets(&mut self, old: &Settings) -> Result<(), String> {
        let mut prev = old.clone();
        for (new, prev) in self.secrets().into_iter().zip(prev.secrets()) {
            if new == MASK { *new = prev.clone(); }
            else if new.contains(MASK) { return Err("a hidden value was partly edited: clear the field and type the whole value".into()); }
        }
        for server in self.servers.iter_mut() {
            let stored = old.servers.iter().find(|s| s.id == server.id);
            if server.rpc_secret == MASK { server.rpc_secret = stored.map(|s| s.rpc_secret.clone()).unwrap_or_default(); }
            for (k, v) in server.options.iter_mut() {
                if v == MASK { *v = stored.and_then(|s| s.options.get(k).cloned()).unwrap_or_default(); }
            }
        }
        for (k, v) in self.aria2_options.iter_mut() {
            if v == MASK { *v = old.aria2_options.get(k).cloned().unwrap_or_default(); }
        }
        Ok(())
    }

    /// Repair the usual copy-and-paste slips before values are stored or tested.
    pub fn normalize(&mut self) {
        let trim = |s: &mut String| *s = s.trim().to_string();
        for s in [&mut self.rpc_url, &mut self.gntp.host, &mut self.gntp.icon, &mut self.telegram.bot_token,
                  &mut self.telegram.chat_id, &mut self.email.host, &mut self.email.username, &mut self.email.from,
                  &mut self.email.to, &mut self.webhook.url, &mut self.ntfy.url, &mut self.ntfy.token] {
            trim(s);
        }
        let t = &mut self.telegram.bot_token;
        let bare = t.trim_start_matches("https://").trim_start_matches("api.telegram.org/");
        let bare = bare.strip_prefix("bot").unwrap_or(bare);
        *t = bare.split('/').next().unwrap_or("").to_string();
        for url in [&mut self.webhook.url, &mut self.ntfy.url] {
            if !url.is_empty() && !url.contains("://") { *url = format!("http://{url}"); }
        }
        let e = &mut self.email;
        // A bare name in "From" is a display name for the account address.
        if !e.from.is_empty() && !e.from.contains('@') && e.username.contains('@') {
            e.from = format!("\"{}\" <{}>", e.from.replace(['"', '\\'], ""), e.username);
        }
        self.aria2_options.retain(|_, v| !v.trim().is_empty());
        trim(&mut self.default_name);
        if self.default_name.is_empty() { self.default_name = "Default".into(); }
        for server in self.servers.iter_mut() {
            trim(&mut server.name);
            trim(&mut server.rpc_url);
            if !server.rpc_url.is_empty() && !server.rpc_url.contains("://") { server.rpc_url = format!("http://{}", server.rpc_url); }
            if server.id.is_empty() || server.id == DEFAULT {
                server.id = crate::auth::random_token(8);
                server.options.entry("max-concurrent-downloads".into()).or_insert_with(|| "1".into());
            }
            server.options.retain(|_, v| !v.trim().is_empty());
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if !self.rpc_url.starts_with("http://") && !self.rpc_url.starts_with("https://") {
            return Err("RPC URL must start with http:// or https://".into());
        }
        self.timezone.parse::<Tz>().map_err(|_| format!("unknown timezone {}", self.timezone))?;
        if !(500..=10_000).contains(&self.poll_ms) { return Err("poll interval must be 500-10000 ms".into()); }
        if !(1..=365).contains(&self.retention_days) { return Err("retention must be 1-365 days".into()); }
        let hooks = std::env::var("ARIA2_ALLOW_HOOKS").is_ok_and(|v| v == "true");
        let mut names = vec![self.default_name.to_lowercase()];
        for server in &self.servers {
            if server.name.is_empty() { return Err("every server needs a name".into()); }
            if names.contains(&server.name.to_lowercase()) { return Err(format!("server name '{}' is used twice", server.name)); }
            names.push(server.name.to_lowercase());
            if !server.rpc_url.starts_with("http://") && !server.rpc_url.starts_with("https://") {
                return Err(format!("server '{}': RPC URL must start with http:// or https://", server.name));
            }
        }
        for (k, v) in self.aria2_options.iter().chain(self.servers.iter().flat_map(|s| &s.options)) {
            if crate::daemon::find(k).is_none() { return Err(format!("unknown aria2 option '{k}'")); }
            if let Some(why) = crate::daemon::locked(k, hooks) { return Err(format!("'{k}': {why}")); }
            // A newline would smuggle extra lines into aria2.conf.
            if v.contains(['\r', '\n']) { return Err(format!("'{k}' must be a single line")); }
        }
        for w in &self.windows {
            if parse_time(&w.start).is_none() || parse_time(&w.end).is_none() {
                return Err(format!("window '{}': times must be HH:MM", w.name));
            }
            if w.days.iter().any(|d| *d > 6) { return Err("days must be 0-6".into()); }
            match w.action.as_str() {
                "pause" => {}
                "limit" if !w.limit.is_empty() => {}
                _ => return Err(format!("window '{}': use 'pause', or 'limit' with a speed", w.name)),
            }
        }
        Ok(())
    }
}

fn parse_time(s: &str) -> Option<u32> {
    NaiveTime::parse_from_str(s, "%H:%M").ok().map(|t| t.hour() * 60 + t.minute())
}

impl Window {
    /// Whether the window covers `now`. A window that wraps midnight belongs to its start day.
    pub fn contains<Z: chrono::TimeZone>(&self, now: DateTime<Z>) -> bool {
        let (Some(start), Some(end)) = (parse_time(&self.start), parse_time(&self.end)) else { return false };
        let minute = now.hour() * 60 + now.minute();
        let today = now.weekday().num_days_from_monday() as u8;
        let on = |d: u8| self.days.contains(&d);
        if start <= end {
            on(today) && minute >= start && minute < end
        } else {
            (on(today) && minute >= start) || (on((today + 6) % 7) && minute < end)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};

    #[test]
    fn overnight_window_belongs_to_start_day() {
        let w = Window { name: "night".into(), days: vec![0], start: "22:00".into(), end: "06:00".into(),
                         action: "pause".into(), limit: String::new() };
        // 2026-12-28 is a Monday.
        assert!(w.contains(Utc.with_ymd_and_hms(2026, 12, 28, 23, 0, 0).unwrap()));
        assert!(w.contains(Utc.with_ymd_and_hms(2026, 12, 29, 5, 59, 0).unwrap()));
        assert!(!w.contains(Utc.with_ymd_and_hms(2026, 12, 29, 6, 0, 0).unwrap()));
        assert!(!w.contains(Utc.with_ymd_and_hms(2026, 12, 28, 5, 0, 0).unwrap()));
    }

    #[test]
    fn secrets_round_trip_through_mask() {
        let mut s = Settings::default();
        s.rpc_secret = "abc".into();
        let mut incoming = s.masked();
        assert_eq!(incoming.rpc_secret, MASK);
        incoming.restore_secrets(&s).unwrap();
        assert_eq!(incoming.rpc_secret, "abc");
    }

    #[test]
    fn pasted_values_are_repaired() {
        let mut s = Settings::default();
        s.ntfy.url = " 222.222.222.5:89/androcall ".into();
        s.telegram.bot_token = "bot123:abc\n".into();
        s.email.username = "me@gmail.com".into();
        s.email.from = "Aria Deck".into();
        s.normalize();
        assert_eq!(s.ntfy.url, "http://222.222.222.5:89/androcall");
        assert_eq!(s.telegram.bot_token, "123:abc");
        assert_eq!(s.email.from, "\"Aria Deck\" <me@gmail.com>");
    }

    #[test]
    fn dangerous_options_are_rejected() {
        for k in ["on-download-complete", "rpc-secret", "log", "conf-path", "Dir"] {
            assert!(!option_allowed(k), "{k}");
        }
        assert!(option_allowed("max-concurrent-downloads"));
        assert!(Settings::default().validate().is_ok());
    }
}
