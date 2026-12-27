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

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Gntp { pub enabled: bool, pub host: String, pub port: u16, pub password: String }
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
    fn default() -> Self { Self { enabled: false, host: "127.0.0.1".into(), port: 23053, password: String::new() } }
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

/// Options that could run programs, write arbitrary files or cut off the RPC link.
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

    pub fn masked(&self) -> Self {
        let mut c = self.clone();
        for s in c.secrets() {
            if !s.is_empty() { *s = MASK.into(); }
        }
        c
    }

    /// Replace masked placeholders with the previously stored values.
    pub fn restore_secrets(&mut self, old: &Settings) {
        let mut old = old.clone();
        for (new, prev) in self.secrets().into_iter().zip(old.secrets()) {
            if new == MASK { *new = prev.clone(); }
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if !self.rpc_url.starts_with("http://") && !self.rpc_url.starts_with("https://") {
            return Err("RPC URL must start with http:// or https://".into());
        }
        self.timezone.parse::<Tz>().map_err(|_| format!("unknown timezone {}", self.timezone))?;
        if !(500..=10_000).contains(&self.poll_ms) { return Err("poll interval must be 500-10000 ms".into()); }
        if !(1..=365).contains(&self.retention_days) { return Err("retention must be 1-365 days".into()); }
        if let Some(k) = self.aria2_options.keys().find(|k| !option_allowed(k)) {
            return Err(format!("aria2 option '{k}' is not allowed"));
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
        // let mut s = Settings::default();
        let s = Settings { rpc_secret: "abc".into(), ..Default::default() };
        s.rpc_secret = "abc".into();
        let mut incoming = s.masked();
        assert_eq!(incoming.rpc_secret, MASK);
        incoming.restore_secrets(&s);
        assert_eq!(incoming.rpc_secret, "abc");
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
