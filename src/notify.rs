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

async fn deliver(s: &Settings, channel: &str, event: &str, message: &str) -> Result<()> {
    let title = format!("AriaDeck: {}", event.replace('_', " "));
    let http = reqwest::Client::new();
    // URLs can embed tokens, so strip them from errors before they are logged.
    let clean = |e: reqwest::Error| anyhow::Error::new(e.without_url());
    match channel {
        "gntp" => gntp(s, event, &title, message).await?,
        "telegram" => {
            http.post(format!("https://api.telegram.org/bot{}/sendMessage", s.telegram.bot_token))
                .json(&json!({ "chat_id": s.telegram.chat_id, "text": format!("{title}\n{message}") }))
                .send().await.map_err(clean)?.error_for_status().map_err(clean)?;
        }
        "email" => {
            let e = &s.email;
            let from = if e.from.is_empty() { &e.username } else { &e.from };
            let mail = Message::builder()
                .from(from.parse().context("invalid sender address")?)
                .to(e.to.parse().context("invalid recipient address")?)
                .subject(&title)
                .body(message.to_string())?;
            // Port 465 is implicit TLS; everything else requires STARTTLS.
            let builder = if e.port == 465 {
                AsyncSmtpTransport::<Tokio1Executor>::relay(&e.host)?
            } else {
                AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&e.host)?
            };
            builder.port(e.port)
                .credentials(Credentials::new(e.username.clone(), e.password.replace(' ', "")))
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

async fn gntp_send(s: &Settings, kind: &str, headers: &str) -> Result<()> {
    let salt: [u8; 16] = rand::random();
    let packet = format!("GNTP/1.0 {kind} NONE{}\r\n{headers}\r\n\r\n", gntp_auth(&s.gntp.password, &salt));
    let mut sock = TcpStream::connect((s.gntp.host.as_str(), s.gntp.port)).await?;
    sock.write_all(packet.as_bytes()).await?;
    let mut buf = vec![0u8; 2048];
    let n = sock.read(&mut buf).await?;
    let reply = String::from_utf8_lossy(&buf[..n]);
    if !reply.starts_with("GNTP/1.0 -OK") {
        bail!("Growl rejected {kind}: {}", reply.lines().collect::<Vec<_>>().join(" "));
    }
    Ok(())
}

async fn gntp(s: &Settings, event: &str, title: &str, message: &str) -> Result<()> {
    let mut reg = format!("Application-Name: AriaDeck\r\nNotifications-Count: {}\r\n", crate::settings::EVENTS.len() + 1);
    for name in crate::settings::EVENTS.iter().copied().chain(["test"]) {
        reg.push_str(&format!("\r\nNotification-Name: {name}\r\nNotification-Enabled: True\r\n"));
    }
    gntp_send(s, "REGISTER", reg.trim_end()).await?;
    let oneline = |v: &str| v.replace(['\r', '\n'], " ");
    gntp_send(s, "NOTIFY", &format!(
        "Application-Name: AriaDeck\r\nNotification-Name: {event}\r\nNotification-Title: {}\r\nNotification-Text: {}",
        oneline(title), oneline(message))).await
}
