use crate::{settings::Settings, state::App};
use anyhow::{bail, Context, Result};
use lettre::{transport::smtp::authentication::Credentials, AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::time::Duration;
use tokio::{io::{AsyncReadExt, AsyncWriteExt}, net::TcpStream, time::timeout};

pub const CHANNELS: [&str; 5] = ["gntp", "telegram", "email", "webhook", "ntfy"];

fn enabled(s: &Settings, channel: &str) -> bool {
    match channel {
        "gntp" => s.gntp.enabled,
        "telegram" => s.telegram.enabled,
        "email" => s.email.enabled,
        "webhook" => s.webhook.enabled,
        "ntfy" => s.ntfy.enabled,
        _ => false,
    }
}

/// Show an in-app toast and fan out to every enabled channel without blocking the caller.
pub fn emit(app: &App, event: &'static str, message: String) {
    let s = app.cfg();
    if !s.events.get(event).copied().unwrap_or(true) {
        return;
    }
    let _ = app.events.send(json!({ "type": "toast", "event": event, "message": message }));
    for channel in CHANNELS.into_iter().filter(|c| enabled(&s, c)) {
        let (app, s, message) = (app.clone(), s.clone(), message.clone());
        tokio::spawn(async move {
            let mut result = Ok(());
            for attempt in 0..3u64 {
                tokio::time::sleep(Duration::from_secs(attempt * attempt * 2)).await;
                result = send(&s, channel, event, &message).await;
                if result.is_ok() { break; }
            }
            let error = result.err().map(|e| format!("{e:#}")).unwrap_or_default();
            if !error.is_empty() { tracing::warn!("{channel} notification failed: {error}"); }
            let _ = sqlx::query("INSERT INTO notification_log (event, channel, message, ok, error) VALUES ($1,$2,$3,$4,$5)")
                .bind(event).bind(channel).bind(&message).bind(error.is_empty()).bind(&error)
                .execute(&app.db).await;
        });
    }
}

pub async fn send(s: &Settings, channel: &str, event: &str, message: &str) -> Result<()> {
    timeout(Duration::from_secs(20), deliver(s, channel, event, message))
        .await
        .context("timed out")?
}

/// Name the empty field instead of letting a library fail with a cryptic parse error.
fn require(s: &Settings, channel: &str) -> Result<()> {
    let fields: Vec<(&str, &str)> = match channel {
        "gntp" => vec![("host", &s.gntp.host)],
        "telegram" => vec![("bot token", &s.telegram.bot_token), ("chat ID", &s.telegram.chat_id)],
        "email" => vec![("SMTP host", &s.email.host), ("username", &s.email.username), ("app password", &s.email.password), ("To", &s.email.to)],
        "webhook" => vec![("URL", &s.webhook.url)],
        "ntfy" => vec![("topic URL", &s.ntfy.url)],
        _ => vec![],
    };
    if let Some((name, _)) = fields.into_iter().find(|(_, v)| v.is_empty()) {
        bail!("{channel}: {name} is empty");
    }
    Ok(())
}

async fn deliver(s: &Settings, channel: &str, event: &str, message: &str) -> Result<()> {
    require(s, channel)?;
    let title = format!("AriaDeck: {}", event.replace('_', " "));
    let http = reqwest::Client::new();
    // URLs can embed tokens, so strip them from errors before they are logged.
    let clean = |e: reqwest::Error| anyhow::Error::new(e.without_url());
    match channel {
        "gntp" => gntp(s, event, &title, message).await?,
        "telegram" => {
            let res = http.post(format!("https://api.telegram.org/bot{}/sendMessage", s.telegram.bot_token))
                .json(&json!({ "chat_id": s.telegram.chat_id, "text": format!("{title}\n{message}") }))
                .send().await.map_err(clean)?;
            let status = res.status();
            if !status.is_success() {
                let body: serde_json::Value = res.json().await.unwrap_or_default();
                bail!("Telegram {status}: {}", body["description"].as_str().unwrap_or("no description"));
            }
        }
        "email" => {
            let e = &s.email;
            let from = if e.from.is_empty() { &e.username } else { &e.from };
            let mut mail = Message::builder()
                .from(from.parse().with_context(|| format!("sender '{from}' is not an email address (check Username / From)"))?)
                .subject(&title);
            for to in e.to.split([',', ';']).map(str::trim).filter(|t| !t.is_empty()) {
                mail = mail.to(to.parse().with_context(|| format!("recipient '{to}' is not an email address"))?);
            }
            let mail = mail.body(message.to_string())?;
            // Port 465 is implicit TLS; everything else requires STARTTLS.
            let builder = if e.port == 465 {
                AsyncSmtpTransport::<Tokio1Executor>::relay(&e.host)?
            } else {
                AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&e.host)?
            };
            builder.port(e.port)
                .credentials(Credentials::new(e.username.clone(), e.password.replace(char::is_whitespace, "")))
                .build().send(mail).await?;
        }
        "webhook" => {
            http.post(&s.webhook.url)
                .json(&json!({ "source": "ariadeck", "event": event, "title": title, "message": message }))
                .send().await.map_err(clean)?.error_for_status().map_err(clean)?;
        }
        "ntfy" => {
            let mut req = http.post(&s.ntfy.url).header("Title", &title).body(message.to_string());
            if !s.ntfy.token.is_empty() { req = req.bearer_auth(&s.ntfy.token); }
            req.send().await.map_err(clean)?.error_for_status().map_err(clean)?;
        }
        other => bail!("unknown channel {other}"),
    }
    Ok(())
}

/// GNTP/1.0 key hash: key = SHA256(password + salt), sent as SHA256(key).salt
fn gntp_auth(password: &str, salt: &[u8]) -> String {
    if password.is_empty() {
        return String::new();
    }
    let key = Sha256::new().chain_update(password.as_bytes()).chain_update(salt).finalize();
    format!(" SHA256:{}.{}", hex::encode_upper(Sha256::digest(key)), hex::encode_upper(salt))
}

fn builtin_icon(event: &str) -> &'static [u8] {
    macro_rules! icons {
        ($($name:literal),*) => { match event {
            $($name => include_bytes!(concat!("../assets/icons/", $name, ".png")),)*
            _ => include_bytes!("../assets/icons/app.png"),
        }};
    }
    icons!("added", "started", "paused", "resumed", "complete", "error", "removed", "scheduled",
           "schedule_error", "aria2_down", "aria2_up", "test")
}

/// Icon header values plus the binary resources they refer to.
struct Icons {
    mode: &'static str,
    custom_url: Option<String>,
    custom: Option<Vec<u8>>,
    resources: std::collections::BTreeMap<String, Vec<u8>>,
}

impl Icons {
    fn header(&mut self, name: &str, event: &str) -> String {
        if self.mode == "none" { return String::new(); }
        if self.mode == "url" {
            return self.custom_url.as_ref().map(|u| format!("{name}: {u}\r\n")).unwrap_or_default();
        }
        let bytes = self.custom.clone().unwrap_or_else(|| builtin_icon(event).to_vec());
        if self.mode == "dataurl" {
            use base64::Engine;
            return format!("{name}: data:image/png;base64,{}\r\n", base64::engine::general_purpose::STANDARD.encode(bytes));
        }
        let id = hex::encode(&Sha256::digest(&bytes)[..16]);
        self.resources.insert(id.clone(), bytes);
        format!("{name}: x-growl-resource://{id}\r\n")
    }
}

async fn gntp_send(s: &Settings, kind: &str, sections: Vec<String>, resources: &std::collections::BTreeMap<String, Vec<u8>>) -> Result<()> {
    let salt: [u8; 16] = rand::random();
    let mut packet = format!("GNTP/1.0 {kind} NONE{}\r\n", gntp_auth(&s.gntp.password, &salt)).into_bytes();
    for section in sections {
        packet.extend_from_slice(section.as_bytes());
        packet.extend_from_slice(b"\r\n");
    }
    for (id, bytes) in resources {
        packet.extend_from_slice(format!("Identifier: {id}\r\nLength: {}\r\n\r\n", bytes.len()).as_bytes());
        packet.extend_from_slice(bytes);
        packet.extend_from_slice(b"\r\n\r\n");
    }
    let mut sock = TcpStream::connect((s.gntp.host.as_str(), s.gntp.port)).await
        .with_context(|| format!("cannot reach Growl at {}:{}", s.gntp.host, s.gntp.port))?;
    sock.write_all(&packet).await?;
    let mut buf = vec![0u8; 2048];
    let n = sock.read(&mut buf).await?;
    let reply = String::from_utf8_lossy(&buf[..n]);
    if !reply.starts_with("GNTP/1.0 -OK") {
        bail!("Growl rejected {kind}: {}", reply.lines().collect::<Vec<_>>().join(" "));
    }
    Ok(())
}

async fn gntp_attempt(s: &Settings, mode: &'static str, custom_url: Option<String>, custom: Option<Vec<u8>>,
                      event: &str, title: &str, message: &str) -> Result<()> {
    let mut icons = Icons { mode, custom_url, custom, resources: Default::default() };
    let names: Vec<&str> = crate::settings::EVENTS.iter().copied().chain(["test"]).collect();
    let mut sections = vec![format!("Application-Name: AriaDeck\r\n{}Notifications-Count: {}\r\n",
        icons.header("Application-Icon", "app"), names.len())];
    for name in names {
        sections.push(format!("Notification-Name: {name}\r\nNotification-Enabled: True\r\n{}",
            icons.header("Notification-Icon", name)));
    }
    gntp_send(s, "REGISTER", sections, &icons.resources).await?;

    icons.resources.clear();
    let oneline = |v: &str| v.replace(['\r', '\n'], " ");
    let body = format!("Application-Name: AriaDeck\r\nNotification-Name: {event}\r\nNotification-Title: {}\r\nNotification-Text: {}\r\n{}",
        oneline(title), oneline(message), icons.header("Notification-Icon", event));
    gntp_send(s, "NOTIFY", vec![body], &icons.resources).await
}

/// `auto`: a custom http(s) icon is sent as a URL; otherwise binary, then data URL, then none,
/// because Growl implementations differ in which of these they accept.
async fn gntp(s: &Settings, event: &str, title: &str, message: &str) -> Result<()> {
    let icon = s.gntp.icon.as_str();
    let url = (icon.starts_with("http://") || icon.starts_with("https://")).then(|| icon.to_string());
    let modes: &[&'static str] = match s.gntp.icon_mode.as_str() {
        "binary" => &["binary"],
        "dataurl" => &["dataurl"],
        "url" => &["url"],
        "none" => &["none"],
        _ if url.is_some() => &["url", "none"],
        _ => &["binary", "dataurl", "none"],
    };
    let custom = if icon.is_empty() || modes[0] == "url" || modes[0] == "none" {
        None
    } else if let Some(u) = &url {
        Some(reqwest::get(u).await?.error_for_status()?.bytes().await?.to_vec())
    } else {
        Some(tokio::fs::read(icon).await.with_context(|| format!("cannot read icon file {icon}"))?)
    };
    let mut last = Ok(());
    for mode in modes {
        last = gntp_attempt(s, mode, url.clone(), custom.clone(), event, title, message).await;
        if last.is_ok() { break; }
    }
    last
}
