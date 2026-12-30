//! Non-interactive subcommands.
use crate::client::{clean, num, percent, size, text, Client};
use anyhow::{bail, Context, Result};
use base64::Engine;
use clap::Subcommand;
use serde_json::{json, Map, Value};

#[derive(Subcommand)]
pub enum Command {
    /// Sign in and remember the session
    Login { #[arg(default_value = "admin")] username: String },
    Logout,
    /// Interactive mode (also the default)
    Tui,
    /// Show the queue
    List { #[arg(long)] json: bool },
    /// Add links, magnets, or a .torrent / .metalink file
    Add {
        uris: Vec<String>,
        #[arg(long)] file: Option<std::path::PathBuf>,
        #[arg(long)] dir: Option<String>,
        #[arg(long)] out: Option<String>,
        #[arg(long)] limit: Option<String>,
        /// Extra aria2 option, repeatable
        #[arg(short = 'o', long = "option", value_name = "KEY=VALUE")] options: Vec<String>,
    },
    Pause { gid: String },
    Resume { gid: String },
    #[command(alias = "rm")]
    Remove { gid: String },
    Up { gid: String },
    Down { gid: String },
    Top { gid: String },
    PauseAll,
    ResumeAll,
    /// Clear finished entries from the queue view
    Purge,
    /// Details and speed graph of one download
    Info { gid: String },
    /// Total speed graph
    Graph { #[arg(long, default_value_t = 60)] minutes: u32 },
    /// Past downloads
    History {
        #[arg(long, default_value = "")] search: String,
        #[arg(long, default_value_t = 0)] page: u32,
        #[arg(long)] clear: bool,
    },
    /// Timed downloads
    #[command(subcommand)]
    Schedule(Schedule),
    /// aria2c options
    #[command(subcommand)]
    Options(Options),
    /// AriaDeck settings, addressed with dot paths such as telegram.chat_id or windows.0.start
    #[command(subcommand)]
    Settings(SettingsCmd),
    /// aria2 servers
    #[command(subcommand)]
    Servers(Servers),
    /// Send a test notification
    Test { channel: String },
    /// Recent notification deliveries
    Notifications,
    /// Change the password
    Passwd,
}

#[derive(Subcommand)]
pub enum Servers {
    List,
    /// e.g. servers add nas http://192.168.1.5:6800/jsonrpc --secret S
    Add { name: String, #[arg(value_name = "RPC_URL")] rpc_url: String, #[arg(long, default_value = "")] secret: String },
    Rm { name: String },
}

#[derive(Subcommand)]
pub enum Schedule {
    List,
    Add {
        uris: Vec<String>,
        #[arg(long, default_value = "Untitled")] name: String,
        /// Local time "YYYY-MM-DD HH:MM" or RFC 3339
        #[arg(long)] at: String,
        /// hourly, daily, weekly or a number of seconds
        #[arg(long)] repeat: Option<String>,
    },
    Rm { id: i64 },
}

#[derive(Subcommand)]
pub enum Options {
    List { #[arg(default_value = "")] filter: String },
    Set { #[arg(required = true, value_name = "KEY=VALUE")] pairs: Vec<String> },
    Unset { #[arg(required = true)] keys: Vec<String> },
}

#[derive(Subcommand)]
pub enum SettingsCmd {
    Show,
    Set { path: String, value: String },
}

pub fn pair(s: &str) -> Result<(String, String)> {
    let (k, v) = s.split_once('=').with_context(|| format!("'{s}' is not KEY=VALUE"))?;
    Ok((k.trim().into(), v.into()))
}

pub fn read_upload(path: &std::path::Path) -> Result<(&'static str, String)> {
    let kind = if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("torrent")) { "torrent" } else { "metalink" };
    let bytes = std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
    Ok((kind, base64::engine::general_purpose::STANDARD.encode(bytes)))
}

/// "YYYY-MM-DD HH:MM" in local time, or RFC 3339, to UTC RFC 3339.
pub fn parse_time(s: &str) -> Result<String> {
    use chrono::{DateTime, Local, NaiveDateTime, TimeZone, Utc};
    let utc = match DateTime::parse_from_rfc3339(s) {
        Ok(t) => t.with_timezone(&Utc),
        Err(_) => {
            let naive = NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").context("time must be YYYY-MM-DD HH:MM")?;
            Local.from_local_datetime(&naive).earliest().context("that local time does not exist")?.with_timezone(&Utc)
        }
    };
    Ok(utc.to_rfc3339())
}

pub fn parse_repeat(s: &str) -> Result<Option<u64>> {
    Ok(match s.trim() {
        "" | "once" => None,
        "hourly" => Some(3600),
        "daily" => Some(86_400),
        "weekly" => Some(604_800),
        n => Some(n.parse().context("repeat: once, hourly, daily, weekly or seconds")?),
    })
}

/// Set a value addressed by a dot path, keeping the existing JSON type.
pub fn set_path(root: &mut Value, path: &str, raw: &str) -> Result<()> {
    let pointer = format!("/{}", path.replace('.', "/"));
    let slot = root.pointer_mut(&pointer).with_context(|| format!("unknown setting '{path}'"))?;
    *slot = match slot {
        Value::String(_) => json!(raw),
        Value::Bool(_) => json!(raw.parse::<bool>().context("expected true or false")?),
        Value::Number(_) => json!(raw.parse::<i64>().context("expected a number")?),
        _ => serde_json::from_str(raw).context("expected JSON")?,
    };
    Ok(())
}

fn prompt_secret(label: &str) -> Result<String> {
    use crossterm::{event::{read, Event, KeyCode, KeyEventKind, KeyModifiers}, terminal};
    use std::io::{IsTerminal, Write};
    if !std::io::stdin().is_terminal() {
        let mut line = String::new();
        std::io::stdin().read_line(&mut line)?;
        return Ok(line.trim_end_matches(['\r', '\n']).into());
    }
    eprint!("{label}: ");
    std::io::stderr().flush()?;
    terminal::enable_raw_mode()?;
    let mut value = String::new();
    let result = loop {
        match read() {
            Ok(Event::Key(k)) if k.kind != KeyEventKind::Release => match k.code {
                KeyCode::Enter => break Ok(()),
                KeyCode::Char('c') if k.modifiers.contains(KeyModifiers::CONTROL) => break Err(anyhow::anyhow!("cancelled")),
                KeyCode::Char(c) => value.push(c),
                KeyCode::Backspace => { value.pop(); }
                _ => {}
            },
            Ok(_) => {}
            Err(e) => break Err(e.into()),
        }
    };
    terminal::disable_raw_mode()?;
    eprintln!();
    result.map(|()| value)
}

fn spark_chart(samples: &[Value]) {
    if samples.is_empty() { println!("(no speed recorded)"); return; }
    const WIDTH: usize = 70;
    const HEIGHT: usize = 8;
    let step = samples.len().div_ceil(WIDTH);
    let values: Vec<u64> = samples.chunks(step).map(|c| c.iter().map(|s| num(&s["down"])).sum::<u64>() / c.len() as u64).collect();
    let max = values.iter().copied().max().unwrap_or(0).max(1);
    for row in (1..=HEIGHT).rev() {
        let line: String = values.iter().map(|v| {
            let eighths = (*v as f64 / max as f64 * (HEIGHT * 8) as f64).round() as usize;
            let here = eighths.saturating_sub((row - 1) * 8).min(8);
            [' ', '▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'][here]
        }).collect();
        let label = if row == HEIGHT { format!("{}/s", size(max)) } else { String::new() };
        println!("{line}  {label}");
    }
    println!("{}", "─".repeat(values.len()));
}

fn row(d: &Value) {
    println!("{:<8} {:<9} {:>5.1}% {:>10} {:>12}  {}", &text(&d["gid"]).chars().take(8).collect::<String>(), text(&d["status"]),
        percent(d), size(num(d.get("totalLength").unwrap_or(&d["total"]))),
        d.get("downloadSpeed").map(|s| format!("{}/s", size(num(s)))).unwrap_or_default(), clean(&text(&d["name"])));
}

/// Save settings or options and surface the server's warning.
fn report(reply: Value) {
    match reply["warning"].as_str() {
        Some(w) => eprintln!("warning: {w}"),
        None => println!("saved and applied"),
    }
}

pub async fn run(mut c: Client, command: Command) -> Result<()> {
    match command {
        Command::Tui => unreachable!("handled by main"),
        Command::Login { username } => {
            let password = match std::env::var("ARIADECK_PASSWORD") { Ok(p) => p, Err(_) => prompt_secret("Password")? };
            c.login(&username, &password).await?;
            println!("signed in to {}", c.base);
        }
        Command::Logout => { c.logout().await?; println!("signed out"); }
        Command::List { json } => {
            let snap = c.snapshot().await?;
            if json { println!("{}", serde_json::to_string_pretty(&snap)?); return Ok(()); }
            println!("↓ {}/s  ↑ {}/s", size(num(&snap["stat"]["downloadSpeed"])), size(num(&snap["stat"]["uploadSpeed"])));
            snap["items"].as_array().into_iter().flatten().for_each(row);
        }
        Command::Add { uris, file, dir, out, limit, options } => {
            let mut map = Map::new();
            for (k, v) in [("dir", dir), ("out", out), ("max-download-limit", limit)] {
                if let Some(v) = v { map.insert(k.into(), json!(v)); }
            }
            for o in &options { let (k, v) = pair(o)?; map.insert(k, json!(v)); }
            let body = match file {
                Some(f) => { let (kind, data) = read_upload(&f)?; json!({ kind: data, "options": map }) }
                None if uris.is_empty() => bail!("give at least one link, or --file"),
                None => json!({ "uris": uris.iter().flat_map(|u| crate::links::split(u)).collect::<Vec<_>>(), "options": map }),
            };
            for gid in c.post("/downloads", body).await?["gids"].as_array().into_iter().flatten() {
                println!("added {}", text(gid));
            }
        }
        Command::Pause { gid } => action(&c, &gid, "pause").await?,
        Command::Resume { gid } => action(&c, &gid, "resume").await?,
        Command::Up { gid } => action(&c, &gid, "up").await?,
        Command::Down { gid } => action(&c, &gid, "down").await?,
        Command::Top { gid } => action(&c, &gid, "top").await?,
        Command::Remove { gid } => { c.delete(&format!("/downloads/{}", c.resolve(&gid).await?)).await?; println!("removed"); }
        Command::PauseAll => { c.post("/actions/pause-all", json!({})).await?; }
        Command::ResumeAll => { c.post("/actions/resume-all", json!({})).await?; }
        Command::Purge => { c.post("/actions/purge", json!({})).await?; }
        Command::Info { gid } => {
            let gid = c.resolve(&gid).await?;
            match c.get(&format!("/downloads/{gid}")).await {
                Ok(d) => {
                    println!("{gid}  {}  {:.1}% of {}", text(&d["status"]), percent(&d), size(num(&d["totalLength"])));
                    for f in d["files"].as_array().into_iter().flatten() { println!("  {}", clean(&text(&f["path"]))); }
                    if let Some(e) = d["errorMessage"].as_str() { if !e.is_empty() { println!("error: {}", clean(e)); } }
                }
                Err(e) => println!("{gid}  no longer in aria2 ({e})"),
            }
            spark_chart(c.get(&format!("/downloads/{gid}/speed")).await?.as_array().map_or(&[], Vec::as_slice));
        }
        Command::Graph { minutes } => spark_chart(c.get(&format!("/speed?minutes={minutes}")).await?.as_array().map_or(&[], Vec::as_slice)),
        Command::History { search, page, clear } => {
            if clear { c.delete("/history").await?; println!("history cleared"); return Ok(()); }
            let reply = c.call(reqwest::Method::GET, &format!("/history?page={page}&q={}", encode(&search)), None).await?;
            reply.as_array().into_iter().flatten().for_each(row);
        }
        Command::Schedule(s) => match s {
            Schedule::List => {
                for s in c.get("/schedules").await?.as_array().into_iter().flatten() {
                    let next = if s["enabled"] == true { text(&s["run_at"]) } else { "done".into() };
                    println!("{:<5} {:<25} {}  {}", num(&s["id"]), next, clean(&text(&s["name"])), clean(&text(&s["last_error"])));
                }
            }
            Schedule::Add { uris, name, at, repeat } => {
                c.post("/schedules", json!({ "name": name, "uris": uris, "run_at": parse_time(&at)?,
                    "repeat_secs": parse_repeat(repeat.as_deref().unwrap_or(""))? })).await?;
                println!("scheduled");
            }
            Schedule::Rm { id } => { c.delete(&format!("/schedules/{id}")).await?; println!("deleted"); }
        },
        Command::Options(o) => {
            let data = c.get("/aria2/options").await?;
            let all = data["options"].as_array().cloned().unwrap_or_default();
            let mut values: Map<String, Value> = all.iter().filter(|o| !o["value"].is_null())
                .map(|o| (text(&o["name"]), o["value"].clone())).collect();
            match o {
                Options::List { filter } => {
                    for o in all.iter().filter(|o| text(&o["name"]).contains(&filter)) {
                        let shown = if o["value"].is_null() { format!("({})", text(&o["current"])) } else { text(&o["value"]) };
                        println!("{:<38} {}", text(&o["name"]), clean(&shown));
                    }
                    return Ok(());
                }
                Options::Set { pairs } => for p in &pairs { let (k, v) = pair(p)?; values.insert(k, json!(v)); },
                Options::Unset { keys } => for k in &keys { values.remove(k); },
            }
            report(c.put("/aria2/options", json!({ "options": values })).await?);
        }
        Command::Settings(s) => {
            let mut settings = c.get("/settings").await?;
            match s {
                SettingsCmd::Show => println!("{}", serde_json::to_string_pretty(&settings)?),
                SettingsCmd::Set { path, value } => {
                    set_path(&mut settings, &path, &value)?;
                    report(c.put("/settings", settings).await?);
                }
            }
        }
        Command::Servers(cmd) => {
            if let Servers::List = cmd {
                for (id, name) in c.servers().await? { println!("{:<10} {}", id, clean(&name)); }
                return Ok(());
            }
            let mut s = c.get("/settings").await?;
            let list = s["servers"].as_array_mut().context("server does not support several aria2 servers")?;
            match cmd {
                Servers::Add { name, rpc_url, secret } => list.push(json!({ "id": "", "name": name, "rpc_url": rpc_url, "rpc_secret": secret, "options": {} })),
                Servers::Rm { name } => {
                    let before = list.len();
                    list.retain(|x| !text(&x["name"]).eq_ignore_ascii_case(&name) && text(&x["id"]) != name);
                    if list.len() == before { bail!("no extra server '{name}'"); }
                }
                Servers::List => {}
            }
            report(c.put("/settings", s).await?);
        }
        Command::Test { channel } => {
            let settings = c.get("/settings").await?;
            c.post(&format!("/notifications/test/{}", encode(&channel)), settings).await?;
            println!("test sent");
        }
        Command::Notifications => {
            for n in c.get("/notifications").await?.as_array().into_iter().flatten() {
                println!("{}  {:<8} {:<10} {}", text(&n["at"]), text(&n["channel"]), text(&n["event"]),
                    if n["ok"] == true { "sent".into() } else { clean(&text(&n["error"])) });
            }
        }
        Command::Passwd => {
            let current = prompt_secret("Current password")?;
            let new = prompt_secret("New password")?;
            c.post("/password", json!({ "current": current, "new": new })).await?;
            println!("password changed; sign in again");
        }
    }
    Ok(())
}

pub fn encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

async fn action(c: &Client, gid: &str, action: &str) -> Result<()> {
    c.post(&format!("/downloads/{}/{action}", c.resolve(gid).await?), json!({})).await?;
    println!("ok");
    Ok(())
}
