//! Full-screen mode. Network work runs in tasks and reports back over one channel.
use crate::{links, client::*, commands::{encode, pair, parse_repeat, parse_time, read_upload, set_path}};
use anyhow::Result;
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::{
    prelude::*,
    symbols::Marker,
    widgets::{Axis, Block, Chart, Clear, Dataset, GraphType, List, ListItem, ListState, Paragraph, Tabs, Wrap},
};
use serde_json::{json, Map, Value};
use std::{collections::{HashMap, VecDeque}, time::{Duration, Instant}};
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};

const TABS: [&str; 5] = ["Downloads", "History", "Schedule", "aria2 options", "Settings"];
const RANGES: [(u32, &str); 4] = [(0, "live"), (60, "1 hour"), (1440, "24 hours"), (10080, "7 days")];

enum Msg { Key(KeyEvent), Paste(String), Servers(Vec<(String, String)>), Redraw, Server(Value), Offline(String), Data(What, Value), Done(String), Failed(String), SignedIn(Client) }
#[derive(Clone)]
enum What { History, Schedules, Options, Settings, Speed, Detail(String), DetailSpeed(String), Log }

struct Field { label: String, value: String, secret: bool }
fn field(label: &str, value: &str) -> Field { Field { label: label.into(), value: value.into(), secret: false } }
fn secret(label: &str) -> Field { Field { label: label.into(), value: String::new(), secret: true } }

#[derive(Clone)]
enum Submit { Login, NewServer, Add, Schedule, Window, Password, Option(String), Setting(String), Search, Filter }
struct Form { title: String, fields: Vec<Field>, at: usize, submit: Submit, help: String }
enum Popup { None, Servers(usize), Form(Form), Detail(String), Confirm(String, Confirm), Text(String, String) }
#[derive(Clone)]
enum Confirm { Remove(String), ClearHistory, DeleteSchedule(i64), DeleteWindow(usize), DeleteServer(usize) }

struct App {
    client: Client,
    servers: Vec<(String, String)>,
    tx: UnboundedSender<Msg>,
    tab: usize,
    cursor: [usize; 5],
    popup: Popup,
    snap: Value,
    live: VecDeque<(u64, u64)>,
    sparks: HashMap<String, VecDeque<u64>>,
    range: usize,
    ranged: Vec<(u64, u64)>,
    history: Vec<Value>,
    page: u32,
    search: String,
    schedules: Vec<Value>,
    options: Vec<Value>,
    managed: bool,
    filter: String,
    settings: Value,
    detail: Value,
    detail_speed: Vec<(u64, u64)>,
    notice: (String, bool, Instant),
    dark: bool,
    events: Option<tokio::task::JoinHandle<()>>,
    quit: bool,
}

fn samples(v: &Value) -> Vec<(u64, u64)> { v.as_array().into_iter().flatten().map(|s| (num(&s["down"]), num(&s["up"]))).collect() }

/// Flatten settings into editable `dot.path` rows. aria2 options have their own tab.
fn flatten(prefix: &str, v: &Value, out: &mut Vec<(String, Value)>) {
    let join = |k: &str| if prefix.is_empty() { k.to_string() } else { format!("{prefix}.{k}") };
    match v {
        Value::Object(m) => m.iter().filter(|(k, _)| !(prefix.is_empty() && *k == "aria2_options")).for_each(|(k, v)| flatten(&join(k), v, out)),
        Value::Array(a) if prefix == "windows" || prefix == "servers" => a.iter().enumerate().for_each(|(i, v)| flatten(&join(&i.to_string()), v, out)),
        other if !(prefix.starts_with("servers.") && (prefix.ends_with(".id") || prefix.contains(".options"))) => out.push((prefix.to_string(), other.clone())),
        _ => {}
    }
}

impl App {
    fn color(&self, dark: u32, light: u32) -> Color {
        let hex = if self.dark { dark } else { light };
        Color::Rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
    }
    fn ink(&self) -> Color { self.color(0xe4ecf1, 0x14212b) }
    fn paper(&self) -> Color { self.color(0x0f171e, 0xeef1f3) }
    fn mute(&self) -> Color { self.color(0x8fa1ae, 0x5b6b78) }
    fn down(&self) -> Color { self.color(0x3fd6b8, 0x00806c) }
    fn up(&self) -> Color { self.color(0xf0b04a, 0xa86400) }
    fn bad(&self) -> Color { self.color(0xff8a80, 0xb3261e) }

    fn say(&mut self, message: impl Into<String>, error: bool) { self.notice = (clean(&message.into()), error, Instant::now()); }

    fn items(&self) -> Vec<Value> { self.snap["items"].as_array().cloned().unwrap_or_default() }
    fn shown_options(&self) -> Vec<&Value> {
        let f = self.filter.to_lowercase();
        self.options.iter().filter(|o| text(&o["name"]).contains(&f) || text(&o["help"]).to_lowercase().contains(&f)).collect()
    }
    fn setting_rows(&self) -> Vec<(String, Value)> { let mut out = Vec::new(); flatten("", &self.settings, &mut out); out }
    fn rows(&self) -> usize {
        match self.tab {
            0 => self.items().len(),
            1 => self.history.len(),
            2 => self.schedules.len(),
            3 => self.shown_options().len(),
            _ => self.setting_rows().len(),
        }
    }
    fn selected(&self) -> usize { self.cursor[self.tab].min(self.rows().saturating_sub(1)) }

    fn fetch(&self, what: What, path: String) {
        let (c, tx) = (self.client.clone(), self.tx.clone());
        tokio::spawn(async move {
            let msg = match c.get(&path).await { Ok(v) => Msg::Data(what, v), Err(e) => match what {
                What::Detail(_) => Msg::Data(what, Value::Null), // gone from aria2
                _ => Msg::Failed(format!("{e:#}")),
            } };
            let _ = tx.send(msg);
        });
    }
    fn send(&self, method: reqwest::Method, path: String, body: Option<Value>, done: &str) {
        let (c, tx, done) = (self.client.clone(), self.tx.clone(), done.to_string());
        tokio::spawn(async move {
            let msg = match c.call(method, &path, body).await {
                Ok(v) => match v["warning"].as_str() { Some(w) => Msg::Failed(w.into()), None => Msg::Done(done) },
                Err(e) => Msg::Failed(format!("{e:#}")),
            };
            let _ = tx.send(msg);
        });
    }
    fn post(&self, path: String, body: Value, done: &str) { self.send(reqwest::Method::POST, path, Some(body), done) }

    fn reload(&self) {
        match self.tab {
            1 => self.fetch(What::History, format!("/history?page={}&q={}", self.page, encode(&self.search))),
            2 => self.fetch(What::Schedules, "/schedules".into()),
            3 => self.fetch(What::Options, "/aria2/options".into()),
            4 => self.fetch(What::Settings, "/settings".into()),
            _ => if self.range > 0 { self.fetch(What::Speed, format!("/speed?minutes={}", RANGES[self.range].0)) },
        }
    }

    fn connect(&mut self) {
        if let Some(t) = self.events.take() { t.abort(); }
        let (c, tx) = (self.client.clone(), self.tx.clone());
        self.events = Some(tokio::spawn(async move {
            loop {
                let out = tx.clone();
                let result = c.events(move |v| out.send(Msg::Server(v)).is_ok()).await;
                if let Err(e) = result { if tx.send(Msg::Offline(format!("{e:#}"))).is_err() { break; } }
                tokio::time::sleep(Duration::from_secs(3)).await;
            }
        }));
    }

    fn load_servers(&self) {
        let (c, tx) = (self.client.clone(), self.tx.clone());
        tokio::spawn(async move { if let Ok(list) = c.servers().await { let _ = tx.send(Msg::Servers(list)); } });
    }

    fn server_name(&self) -> String {
        self.servers.iter().find(|s| s.0 == self.client.server).map_or_else(|| "Default".into(), |s| clean(&s.1))
    }

    fn select_server(&mut self, index: usize) {
        let Some((id, name)) = self.servers.get(index).cloned() else { return };
        self.client.server = id;
        self.snap = Value::Null;
        self.live = std::iter::repeat_n((0, 0), 180).collect();
        (self.sparks, self.cursor, self.page) = (HashMap::new(), [0; 5], 0);
        (self.history, self.schedules, self.options, self.ranged) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        self.connect();
        self.reload();
        self.say(format!("server: {name}"), false);
    }

    fn login_form(&mut self) {
        self.popup = Popup::Form(Form { title: format!("Sign in to {}", self.client.base), fields: vec![field("Username", "admin"), secret("Password")],
            at: 1, submit: Submit::Login, help: "Enter signs in, Esc quits".into() });
    }
    fn form(&mut self, title: &str, submit: Submit, fields: Vec<Field>, help: &str) {
        self.popup = Popup::Form(Form { title: title.into(), fields, at: 0, submit, help: help.into() });
    }

    fn open_detail(&mut self, gid: String) {
        (self.detail, self.detail_speed) = (Value::Null, Vec::new());
        self.fetch(What::Detail(gid.clone()), format!("/downloads/{gid}"));
        self.fetch(What::DetailSpeed(gid.clone()), format!("/downloads/{gid}/speed"));
        self.popup = Popup::Detail(gid);
    }

    fn on(&mut self, msg: Msg) {
        match msg {
            Msg::Key(k) => self.key(k),
            Msg::Paste(text) => {
                // Pasted line breaks separate links; they must not submit the form.
                if let Popup::Form(f) = &mut self.popup { f.fields[f.at].value.push_str(text.trim_end_matches(['\r', '\n'])); }
            }
            Msg::Servers(list) => self.servers = list,
            Msg::Redraw => {}
            Msg::Server(v) => match v["type"].as_str() {
                Some("snapshot") => self.on_snapshot(v),
                Some("toast") => self.say(format!("{}: {}", text(&v["event"]).replace('_', " "), text(&v["message"])), text(&v["event"]).contains("error") || v["event"] == "aria2_down"),
                _ => if self.tab >= 3 { self.reload() },
            },
            Msg::Offline(e) => { self.snap = json!({ "connected": false }); self.say(e, true); }
            Msg::Data(what, v) => {
                let list = || v.as_array().cloned().unwrap_or_default();
                match what {
                    What::History => self.history = list(),
                    What::Schedules => self.schedules = list(),
                    What::Options => { self.managed = v["managed"] == true; self.options = v["options"].as_array().cloned().unwrap_or_default(); }
                    What::Settings => {
                        let mut list = vec![("default".to_string(), text(&v["default_name"]))];
                        list.extend(v["servers"].as_array().into_iter().flatten().map(|x| (text(&x["id"]), text(&x["name"]))));
                        self.servers = list;
                        self.settings = v;
                    }
                    What::Speed => self.ranged = samples(&v),
                    What::Detail(g) => if matches!(&self.popup, Popup::Detail(open) if *open == g) { self.detail = v },
                    What::DetailSpeed(g) => if matches!(&self.popup, Popup::Detail(open) if *open == g) { self.detail_speed = samples(&v) },
                    What::Log => {
                        let lines: Vec<String> = list().iter().map(|n| format!("{}  {} {}  {}", text(&n["at"]).chars().take(19).collect::<String>(),
                            text(&n["channel"]), text(&n["event"]), if n["ok"] == true { "sent".into() } else { clean(&text(&n["error"])) })).collect();
                        self.popup = Popup::Text("Recent notifications".into(), if lines.is_empty() { "None yet.".into() } else { lines.join("\n") });
                    }
                }
            }
            Msg::Done(m) => { self.say(m, false); self.reload(); }
            Msg::Failed(m) => {
                if m.contains("not signed in") { self.login_form(); }
                if m.contains("sign in failed") || m.contains("wrong username") { self.login_form(); }
                self.say(m, true);
                self.reload();
            }
            Msg::SignedIn(c) => { self.client = c; self.popup = Popup::None; self.say("signed in", false); self.connect(); self.load_servers(); self.reload(); }
        }
    }

    fn on_snapshot(&mut self, v: Value) {
        self.snap = v;
        self.live.push_back((num(&self.snap["stat"]["downloadSpeed"]), num(&self.snap["stat"]["uploadSpeed"])));
        while self.live.len() > 180 { self.live.pop_front(); }
        for d in self.items() {
            let q = self.sparks.entry(text(&d["gid"])).or_default();
            q.push_back(num(&d["downloadSpeed"]));
            while q.len() > 12 { q.pop_front(); }
        }
        if let Popup::Detail(g) = &self.popup {
            if let Some(d) = self.items().into_iter().find(|d| text(&d["gid"]) == *g) {
                if d["status"] == "active" { self.detail_speed.push((num(&d["downloadSpeed"]), num(&d["uploadSpeed"]))); }
                self.detail = d;
            }
        }
    }

    fn key(&mut self, k: KeyEvent) {
        if k.code == KeyCode::Char('c') && k.modifiers.contains(KeyModifiers::CONTROL) { self.quit = true; return; }
        match std::mem::replace(&mut self.popup, Popup::None) {
            Popup::Form(mut f) => {
                let n = f.fields.len();
                match k.code {
                    KeyCode::Esc => { if matches!(f.submit, Submit::Login) { self.quit = true; } return; }
                    KeyCode::Tab | KeyCode::Down => f.at = (f.at + 1) % n,
                    KeyCode::BackTab | KeyCode::Up => f.at = (f.at + n - 1) % n,
                    KeyCode::Backspace => { f.fields[f.at].value.pop(); }
                    KeyCode::Char('u') if k.modifiers.contains(KeyModifiers::CONTROL) => f.fields[f.at].value.clear(),
                    KeyCode::Char(c) => f.fields[f.at].value.push(c),
                    KeyCode::Enter => {
                        if let Err(e) = self.submit(&f) { self.say(format!("{e:#}"), true); self.popup = Popup::Form(f); }
                        return;
                    }
                    _ => {}
                }
                self.popup = Popup::Form(f);
            }
            Popup::Confirm(question, what) => {
                if matches!(k.code, KeyCode::Char('y' | 'Y')) { self.confirmed(what); } else if !matches!(k.code, KeyCode::Esc | KeyCode::Char('n')) { self.popup = Popup::Confirm(question, what); }
            }
            Popup::Servers(at) => match k.code {
                KeyCode::Down | KeyCode::Char('j') => self.popup = Popup::Servers((at + 1).min(self.servers.len().saturating_sub(1))),
                KeyCode::Up | KeyCode::Char('k') => self.popup = Popup::Servers(at.saturating_sub(1)),
                KeyCode::Enter => self.select_server(at),
                KeyCode::Esc | KeyCode::Char('q') => {}
                _ => self.popup = Popup::Servers(at),
            },
            popup @ (Popup::Detail(_) | Popup::Text(..)) => if !matches!(k.code, KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q')) { self.popup = popup; },
            Popup::None => self.command(k),
        }
    }

    fn command(&mut self, k: KeyEvent) {
        let at = self.selected();
        match k.code {
            KeyCode::Char('q') => self.quit = true,
            KeyCode::Char('?') => self.popup = Popup::Text("Keys".into(), HELP.into()),
            KeyCode::Char('T') => self.dark = !self.dark,
            KeyCode::Char('s') => {
                let at = self.servers.iter().position(|s| s.0 == self.client.server).unwrap_or(0);
                self.popup = Popup::Servers(at);
            }
            KeyCode::Tab | KeyCode::Right => { self.tab = (self.tab + 1) % 5; self.reload(); }
            KeyCode::BackTab | KeyCode::Left => { self.tab = (self.tab + 4) % 5; self.reload(); }
            KeyCode::Char(c @ '1'..='5') => { self.tab = c as usize - '1' as usize; self.reload(); }
            KeyCode::Down | KeyCode::Char('j') => self.cursor[self.tab] = (at + 1).min(self.rows().saturating_sub(1)),
            KeyCode::Up | KeyCode::Char('k') => self.cursor[self.tab] = at.saturating_sub(1),
            KeyCode::PageDown => self.cursor[self.tab] = (at + 10).min(self.rows().saturating_sub(1)),
            KeyCode::PageUp => self.cursor[self.tab] = at.saturating_sub(10),
            _ => match self.tab {
                0 => self.on_downloads(k.code, at),
                1 => self.on_history(k.code, at),
                2 => self.on_schedules(k.code, at),
                3 => self.on_options(k.code, at),
                _ => self.on_settings(k.code, at),
            },
        }
    }

    fn add_form(&mut self) {
        self.form("Add downloads", Submit::Add, vec![field("Links (paste; spaces in a link are fine)", ""), field("or torrent/metalink file", ""), field("Folder", ""),
            field("File name", ""), field("Speed limit", ""), field("Other options k=v (space separated)", "")], "Tab next field, Enter adds, Esc cancels");
    }

    fn on_downloads(&mut self, key: KeyCode, at: usize) {
        match key {
            KeyCode::Char('a') => return self.add_form(),
            KeyCode::Char('g') => { self.range = (self.range + 1) % RANGES.len(); self.ranged.clear(); return self.reload(); }
            KeyCode::Char('P') => return self.post("/actions/pause-all".into(), json!({}), "all paused"),
            KeyCode::Char('R') => return self.post("/actions/resume-all".into(), json!({}), "all resumed"),
            KeyCode::Char('C') => return self.post("/actions/purge".into(), json!({}), "finished entries cleared"),
            _ => {}
        }
        let Some(d) = self.items().get(at).cloned() else { return };
        let gid = text(&d["gid"]);
        let action = match key {
            KeyCode::Char('p') => "pause",
            KeyCode::Char('r') => "resume",
            KeyCode::Char(' ') => if d["status"] == "paused" { "resume" } else { "pause" },
            KeyCode::Char('u') => "up",
            KeyCode::Char('d') => "down",
            KeyCode::Char('t') => "top",
            KeyCode::Enter => return self.open_detail(gid),
            KeyCode::Char('x') | KeyCode::Delete => {
                self.popup = Popup::Confirm(format!("Remove {}? Files are kept.", clean(&text(&d["name"]))), Confirm::Remove(gid));
                return;
            }
            _ => return,
        };
        self.post(format!("/downloads/{gid}/{action}"), json!({}), action);
    }

    fn on_history(&mut self, key: KeyCode, at: usize) {
        match key {
            KeyCode::Char('/') => self.form("Search history", Submit::Search, vec![field("Name contains", &self.search.clone())], "Enter searches"),
            KeyCode::Char('n') if self.history.len() == 50 => { self.page += 1; self.reload(); }
            KeyCode::Char('b') if self.page > 0 => { self.page -= 1; self.reload(); }
            KeyCode::Char('C') => self.popup = Popup::Confirm("Delete all finished history?".into(), Confirm::ClearHistory),
            KeyCode::Enter => if let Some(d) = self.history.get(at) { self.open_detail(text(&d["gid"])) },
            KeyCode::Char('r') => if let Some(d) = self.history.get(at) {
                if let Some(uri) = d["uris"][0].as_str() {
                    let dir = text(&d["dir"]);
                    let options = if dir.is_empty() { json!({}) } else { json!({ "dir": dir }) };
                    self.post("/downloads".into(), json!({ "uris": [uri], "options": options }), "added again");
                }
            },
            _ => {}
        }
    }

    fn on_schedules(&mut self, key: KeyCode, at: usize) {
        match key {
            KeyCode::Char('a') => {
                let soon = (chrono::Local::now() + chrono::Duration::hours(1)).format("%Y-%m-%d %H:%M").to_string();
                self.form("Schedule a download", Submit::Schedule, vec![field("Name", ""), field("Links (paste)", ""), field("Start (local)", &soon),
                    field("Repeat", "once")], "Repeat: once, hourly, daily, weekly or seconds");
            }
            KeyCode::Char('x') | KeyCode::Delete => if let Some(s) = self.schedules.get(at) {
                self.popup = Popup::Confirm(format!("Delete schedule {}?", clean(&text(&s["name"]))), Confirm::DeleteSchedule(num(&s["id"]) as i64));
            },
            _ => {}
        }
    }

    fn option_values(&self) -> Map<String, Value> {
        self.options.iter().filter(|o| !o["value"].is_null()).map(|o| (text(&o["name"]), o["value"].clone())).collect()
    }
    fn save_option(&self, name: &str, value: &str) {
        let mut values = self.option_values();
        if value.is_empty() { values.remove(name); } else { values.insert(name.into(), json!(value)); }
        self.send(reqwest::Method::PUT, "/aria2/options".into(), Some(json!({ "options": values })), &format!("{name} saved"));
    }

    fn on_options(&mut self, key: KeyCode, at: usize) {
        if key == KeyCode::Char('/') {
            return self.form("Search options", Submit::Filter, vec![field("Name or description", &self.filter.clone())], "Empty shows all");
        }
        let Some(o) = self.shown_options().get(at).map(|o| (*o).clone()) else { return };
        let name = text(&o["name"]);
        match key {
            KeyCode::Enter if !o["locked"].is_null() => self.say(text(&o["locked"]), true),
            KeyCode::Enter => {
                let choices: Vec<String> = o["choices"].as_array().into_iter().flatten().map(text).collect();
                let hint = if choices.is_empty() { format!("Empty = default ({})", text(&o["default"])) } else { format!("{}; empty = default", choices.join(", ")) };
                let mut f = field(&name, &text(&o["value"]));
                f.secret = name.ends_with("passwd");
                self.form("Set aria2 option", Submit::Option(name), vec![f], &hint);
            }
            KeyCode::Char('i') => self.popup = Popup::Text(name, format!("{}\n\nDefault: {}\nCurrent: {}", text(&o["help"]), text(&o["default"]), text(&o["current"]))),
            _ => {}
        }
    }

    fn save_settings(&self, settings: Value, done: &str) { self.send(reqwest::Method::PUT, "/settings".into(), Some(settings), done) }

    fn on_settings(&mut self, key: KeyCode, at: usize) {
        let row = self.setting_rows().get(at).cloned();
        let path = row.as_ref().map(|r| r.0.clone()).unwrap_or_default();
        match key {
            KeyCode::Enter | KeyCode::Char(' ') => if let Some((path, value)) = row {
                if let Value::Bool(b) = value {
                    let mut s = self.settings.clone();
                    if set_path(&mut s, &path, &(!b).to_string()).is_ok() { self.save_settings(s, "saved"); }
                } else {
                    let mut f = field(&path, &text(&value));
                    f.secret = ["password", "rpc_secret", "bot_token", "token", "webhook.url"].iter().any(|k| path.ends_with(k));
                    // A masked value is never edited in place.
                    if f.value == "********" { f.value.clear(); }
                    self.form("Edit setting", Submit::Setting(path), vec![f], "Enter saves, Esc keeps the old value");
                }
            },
            KeyCode::Char('t') => {
                let channel = path.split('.').next().unwrap_or("");
                if ["gntp", "telegram", "email", "webhook", "ntfy"].contains(&channel) {
                    self.post(format!("/notifications/test/{channel}"), self.settings.clone(), "test sent");
                } else { self.say("select a notification channel's row, then press t", true); }
            }
            KeyCode::Char('N') => self.form("Add aria2 server", Submit::NewServer, vec![field("Name", ""), field("RPC URL", "http://127.0.0.1:6800/jsonrpc"), secret("RPC secret")], "Enter adds; switch with s"),
            KeyCode::Char('D') => match path.strip_prefix("servers.").and_then(|r| r.split('.').next()).and_then(|i| i.parse().ok()) {
                Some(i) => self.popup = Popup::Confirm("Remove this aria2 server?".into(), Confirm::DeleteServer(i)),
                None => self.say("select a row of an extra server first", true),
            },
            KeyCode::Char('l') => self.fetch(What::Log, "/notifications".into()),
            KeyCode::Char('n') => self.form("New bandwidth window", Submit::Window, vec![field("Name", "Night"), field("Days (0=Mon..6=Sun)", "0,1,2,3,4,5,6"),
                field("From", "08:00"), field("To", "17:00"), field("Action (pause/limit)", "limit"), field("Limit", "1M")], "Enter adds the window"),
            KeyCode::Char('x') => match path.strip_prefix("windows.").and_then(|r| r.split('.').next()).and_then(|i| i.parse().ok()) {
                Some(i) => self.popup = Popup::Confirm("Delete this bandwidth window?".into(), Confirm::DeleteWindow(i)),
                None => self.say("select a window row first", true),
            },
            KeyCode::Char('w') => self.form("Change password", Submit::Password, vec![secret("Current password"), secret("New password")], "At least 8 characters"),
            _ => {}
        }
    }

    fn confirmed(&mut self, what: Confirm) {
        match what {
            Confirm::Remove(g) => self.send(reqwest::Method::DELETE, format!("/downloads/{g}"), None, "removed"),
            Confirm::ClearHistory => self.send(reqwest::Method::DELETE, "/history".into(), None, "history cleared"),
            Confirm::DeleteSchedule(id) => self.send(reqwest::Method::DELETE, format!("/schedules/{id}"), None, "schedule deleted"),
            Confirm::DeleteServer(i) => {
                let mut s = self.settings.clone();
                if let Some(list) = s["servers"].as_array_mut().filter(|l| i < l.len()) {
                    if list.remove(i)["id"] == self.client.server.as_str() { self.select_server(0); }
                    self.save_settings(s, "server removed");
                }
            }
            Confirm::DeleteWindow(i) => {
                let mut s = self.settings.clone();
                if let Some(w) = s["windows"].as_array_mut().filter(|w| i < w.len()) { w.remove(i); self.save_settings(s, "window deleted"); }
            }
        }
    }

    fn submit(&mut self, f: &Form) -> Result<()> {
        let v: Vec<String> = f.fields.iter().map(|x| x.value.clone()).collect();
        let words = |s: &str| s.split_whitespace().map(str::to_string).collect::<Vec<_>>();
        match &f.submit {
            Submit::Login => {
                let (mut c, tx, user, pass) = (self.client.clone(), self.tx.clone(), v[0].clone(), v[1].clone());
                self.popup = Popup::Text("Signing in".into(), "Please wait…".into());
                tokio::spawn(async move {
                    let _ = tx.send(match c.login(&user, &pass).await { Ok(()) => Msg::SignedIn(c), Err(e) => Msg::Failed(format!("sign in failed: {e:#}")) });
                });
            }
            Submit::Add => {
                let mut options = Map::new();
                for (key, value) in [("dir", &v[2]), ("out", &v[3]), ("max-download-limit", &v[4])] {
                    if !value.is_empty() { options.insert(key.into(), json!(value)); }
                }
                for o in words(&v[5]) { let (k, val) = pair(&o)?; options.insert(k, json!(val)); }
                let body = if !v[1].is_empty() {
                    let (kind, data) = read_upload(std::path::Path::new(v[1].trim().trim_matches('"')))?;
                    json!({ kind: data, "options": options })
                } else {
                    anyhow::ensure!(!v[0].trim().is_empty(), "enter a link or a file");
                    json!({ "uris": links::split(&v[0]), "options": options })
                };
                self.post("/downloads".into(), body, "added to queue");
            }
            Submit::Schedule => self.post("/schedules".into(), json!({ "name": v[0], "uris": links::split(&v[1]), "run_at": parse_time(v[2].trim())?, "repeat_secs": parse_repeat(&v[3])? }), "scheduled"),
            Submit::Window => {
                let days = v[1].split(',').map(|d| d.trim().parse::<u8>()).collect::<Result<Vec<_>, _>>().map_err(|_| anyhow::anyhow!("days are numbers 0-6"))?;
                let mut s = self.settings.clone();
                s["windows"].as_array_mut().ok_or_else(|| anyhow::anyhow!("settings are still loading"))?
                    .push(json!({ "name": v[0], "days": days, "start": v[2], "end": v[3], "action": v[4], "limit": v[5] }));
                self.save_settings(s, "window added");
            }
            Submit::NewServer => {
                let mut s = self.settings.clone();
                s["servers"].as_array_mut().ok_or_else(|| anyhow::anyhow!("settings are still loading"))?
                    .push(json!({ "id": "", "name": v[0], "rpc_url": v[1], "rpc_secret": v[2], "options": {} }));
                self.save_settings(s, "server added");
            }
            Submit::Password => self.post("/password".into(), json!({ "current": v[0], "new": v[1] }), "password changed"),
            Submit::Option(name) => self.save_option(name, &v[0]),
            Submit::Setting(path) => {
                // An empty secret field means "leave it"; type a single '-' to erase it.
                if f.fields[0].secret && v[0].is_empty() { return Ok(()); }
                let value = if f.fields[0].secret && v[0] == "-" { "" } else { &v[0] };
                let mut s = self.settings.clone();
                set_path(&mut s, path, value)?;
                self.save_settings(s, "saved");
            }
            Submit::Search => { self.search = v[0].clone(); self.page = 0; self.reload(); }
            Submit::Filter => { self.filter = v[0].clone(); self.cursor[3] = 0; }
        }
        Ok(())
    }

    fn chart(&self, f: &mut Frame, area: Rect, data: &[(u64, u64)], title: String) {
        let down: Vec<(f64, f64)> = data.iter().enumerate().map(|(i, p)| (i as f64, p.0 as f64)).collect();
        let up: Vec<(f64, f64)> = data.iter().enumerate().map(|(i, p)| (i as f64, p.1 as f64)).collect();
        let max = data.iter().map(|p| p.0.max(p.1)).max().unwrap_or(0).max(1024);
        let set = |d, c: Color| Dataset::default().marker(Marker::Braille).graph_type(GraphType::Line).style(Style::new().fg(c)).data(d);
        let labels = [format!("0"), format!("{}/s", size(max / 2)), format!("{}/s", size(max))];
        let chart = Chart::new(vec![set(&up, self.up()), set(&down, self.down())])
            .block(Block::bordered().title(title).border_style(Style::new().fg(self.mute())))
            .x_axis(Axis::default().bounds([0.0, data.len().saturating_sub(1).max(1) as f64]))
            .y_axis(Axis::default().bounds([0.0, max as f64 * 1.1]).labels(labels).style(Style::new().fg(self.mute())));
        f.render_widget(chart, area);
    }

    fn list(&self, f: &mut Frame, area: Rect, title: String, items: Vec<ListItem>, empty: &str) {
        let block = Block::bordered().title(title).border_style(Style::new().fg(self.mute()));
        if items.is_empty() {
            f.render_widget(Paragraph::new(empty).fg(self.mute()).block(block), area);
            return;
        }
        let mut state = ListState::default().with_selected(Some(self.selected()));
        let list = List::new(items).block(block).highlight_style(Style::new().add_modifier(Modifier::REVERSED)).highlight_symbol("▶ ");
        f.render_stateful_widget(list, area, &mut state);
    }

    fn draw(&self, f: &mut Frame) {
        f.render_widget(Block::new().style(Style::new().bg(self.paper()).fg(self.ink())), f.area());
        let [top, body, status, keys, footer] = Layout::vertical([Constraint::Length(1), Constraint::Min(5), Constraint::Length(1), Constraint::Length(1), Constraint::Length(1)]).areas(f.area());
        let tabs = Tabs::new(TABS.iter().enumerate().map(|(i, t)| format!("{} {t}", i + 1))).select(self.tab)
            .highlight_style(Style::new().fg(self.down()).add_modifier(Modifier::BOLD | Modifier::UNDERLINED));
        f.render_widget(tabs, top);
        let help = match self.tab {
            0 => "a add  space pause/resume  u/d/t move  x remove  enter details  P/R all  C clear  g range  ? help  q quit",
            1 => "enter details  r again  / search  n/b page  C clear  ? help  q quit",
            2 => "a schedule  x delete  ? help  q quit",
            3 => "enter edit  / search  i info  ? help  q quit",
            _ => "enter edit/toggle  t test  l log  n new window  x delete window  w password  ? help  q quit",
        };
        match self.tab {
            0 => {
                let [graph, list] = Layout::vertical([Constraint::Percentage(40), Constraint::Min(4)]).areas(body);
                let data: Vec<(u64, u64)> = if self.range == 0 { self.live.iter().copied().collect() } else { self.ranged.clone() };
                let stat = &self.snap["stat"];
                self.chart(f, graph, &data, format!(" {} (s: change)  ↓ {}/s  ↑ {}/s  [{}] ", self.server_name(), size(num(&stat["downloadSpeed"])), size(num(&stat["uploadSpeed"])), RANGES[self.range].1));
                let items = self.items().iter().map(|d| {
                    let status = text(&d["status"]);
                    let color = match status.as_str() { "active" => self.down(), "paused" => self.up(), "error" => self.bad(), _ => self.mute() };
                    let pct = percent(d);
                    let filled = (pct / 10.0) as usize;
                    let spark = self.sparks.get(&text(&d["gid"])).map(|q| {
                        let max = q.iter().copied().max().unwrap_or(0).max(1);
                        q.iter().map(|v| ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'][(*v * 7 / max) as usize]).collect::<String>()
                    }).unwrap_or_default();
                    ListItem::new(Line::from(vec![
                        Span::styled(format!("{status:<9}"), Style::new().fg(color)),
                        Span::raw(format!("{}{} {pct:>5.1}% {:>10} {:>12}/s ", "█".repeat(filled.min(10)), "░".repeat(10 - filled.min(10)), size(num(&d["totalLength"])), size(num(&d["downloadSpeed"])))),
                        Span::styled(format!("{spark:<12} "), Style::new().fg(self.down())),
                        Span::raw(clean(&text(&d["name"]))),
                    ]))
                }).collect();
                self.list(f, list, " Queue ".into(), items, "The queue is empty. Press a to add.");
            }
            1 => {
                let items = self.history.iter().map(|d| ListItem::new(format!("{:<9} {:>10}  {:<19} {}", text(&d["status"]), size(num(&d["total"])),
                    text(&d["finished_at"]).chars().take(19).collect::<String>(), clean(&text(&d["name"]))))).collect();
                self.list(f, body, format!(" History, page {} {}", self.page + 1, if self.search.is_empty() { String::new() } else { format!("matching '{}' ", self.search) }), items, "No history.");
            }
            2 => {
                let items = self.schedules.iter().map(|s| ListItem::new(format!("{:<20} {:<20} {} {}", clean(&text(&s["name"])),
                    if s["enabled"] == true { text(&s["run_at"]).chars().take(19).collect() } else { "done".to_string() },
                    clean(&s["uris"].as_array().into_iter().flatten().map(text).collect::<Vec<_>>().join(" ")), clean(&text(&s["last_error"]))))).collect();
                self.list(f, body, " Schedules (UTC) ".into(), items, "Nothing scheduled. Press a.");
            }
            3 => {
                let items = self.shown_options().iter().map(|o| {
                    let set = !o["value"].is_null();
                    let value = if set { text(&o["value"]) } else { text(&o["current"]) };
                    let note = if !o["locked"].is_null() { "locked" } else if o["live"] == true { "instant" } else if self.managed { "restart" } else { "managed only" };
                    ListItem::new(Line::from(vec![Span::raw(format!("{:<36}", text(&o["name"]))),
                        Span::styled(format!("{:<36}", clean(&value).chars().take(35).collect::<String>()), Style::new().fg(if set { self.down() } else { self.mute() })),
                        Span::styled(note, Style::new().fg(self.mute()))]))
                }).collect();
                self.list(f, body, format!(" aria2 options ({}) {}", self.shown_options().len(), if self.filter.is_empty() { String::new() } else { format!("matching '{}' ", self.filter) }), items, "Loading…");
            }
            _ => {
                let items = self.setting_rows().iter().map(|(path, v)| ListItem::new(format!("{path:<32} {}", clean(&text(v))))).collect();
                self.list(f, body, " Settings ".into(), items, "Loading…");
            }
        }
        let connected = self.snap["connected"] == true;
        let (notice, error, at) = &self.notice;
        let line = if at.elapsed() < Duration::from_secs(8) && !notice.is_empty() {
            Span::styled(notice.clone(), Style::new().fg(if *error { self.bad() } else { self.down() }))
        } else {
            Span::styled(if connected { "aria2 connected" } else { "aria2 offline" }, Style::new().fg(if connected { self.mute() } else { self.bad() }))
        };
        f.render_widget(Line::from(line), status);
        f.render_widget(Line::from(help).fg(self.mute()), keys);
        f.render_widget(Line::from("Hadi Cahyadi · cumulus13@gmail.com · github.com/cumulus13/ariadeck").fg(self.mute()).centered(), footer);
        self.draw_popup(f);
    }

    fn popup_area(&self, f: &mut Frame, width: u16, height: u16, title: &str) -> Rect {
        let screen = f.area();
        let (w, h) = (width.min(screen.width), height.min(screen.height));
        let area = Rect::new((screen.width - w) / 2, (screen.height - h) / 2, w, h);
        let block = Block::bordered().title(format!(" {title} ")).style(Style::new().bg(self.paper()).fg(self.ink())).border_style(Style::new().fg(self.down()));
        let inner = block.inner(area);
        f.render_widget(Clear, area);
        f.render_widget(block, area);
        inner
    }

    fn draw_popup(&self, f: &mut Frame) {
        match &self.popup {
            Popup::None => {}
            Popup::Servers(at) => {
                let area = self.popup_area(f, 50, self.servers.len() as u16 + 4, "aria2 server");
                let lines: Vec<Line> = self.servers.iter().enumerate().map(|(i, s)| {
                    let mark = if s.0 == self.client.server { "●" } else { " " };
                    let line = Line::from(format!("{mark} {}", clean(&s.1)));
                    if i == *at { line.add_modifier(Modifier::REVERSED) } else { line }
                }).collect();
                f.render_widget(Paragraph::new(lines), area);
            }
            Popup::Confirm(q, _) => {
                let area = self.popup_area(f, 70, 6, "Confirm");
                f.render_widget(Paragraph::new(format!("{q}\n\ny = yes, n = no")).wrap(Wrap { trim: true }), area);
            }
            Popup::Text(title, body) => {
                let area = self.popup_area(f, 90, 22, title);
                f.render_widget(Paragraph::new(body.as_str()).wrap(Wrap { trim: false }), area);
            }
            Popup::Form(form) => {
                let area = self.popup_area(f, 90, form.fields.len() as u16 * 2 + 5, &form.title);
                let mut lines = Vec::new();
                for (i, field) in form.fields.iter().enumerate() {
                    let value = if field.secret { "•".repeat(field.value.chars().count()) } else { field.value.clone() };
                    // Keep the end of long values visible while typing.
                    let skip = value.chars().count().saturating_sub(area.width.saturating_sub(4) as usize);
                    let value: String = value.chars().skip(skip).collect();
                    let active = i == form.at;
                    lines.push(Line::from(field.label.as_str()).fg(if active { self.down() } else { self.mute() }));
                    lines.push(Line::from(format!("{} {value}{}", if active { "›" } else { " " }, if active { "▏" } else { "" })));
                }
                lines.push(Line::from(""));
                lines.push(Line::from(form.help.as_str()).fg(self.mute()));
                if self.notice.1 && self.notice.2.elapsed() < Duration::from_secs(8) { lines.push(Line::from(self.notice.0.as_str()).fg(self.bad())); }
                f.render_widget(Paragraph::new(lines), area);
            }
            Popup::Detail(gid) => {
                let d = &self.detail;
                let record = self.history.iter().find(|h| text(&h["gid"]) == *gid);
                let d = if d.is_null() { record.unwrap_or(&Value::Null) } else { d };
                let name = record.map(|r| text(&r["name"])).or_else(|| self.items().iter().find(|i| text(&i["gid"]) == *gid).map(|i| text(&i["name"]))).unwrap_or_else(|| gid.clone());
                let area = self.popup_area(f, 100, 26, &clean(&name));
                let [head, graph, files] = Layout::vertical([Constraint::Length(3), Constraint::Min(6), Constraint::Length(8)]).areas(area);
                let total = num(d.get("totalLength").unwrap_or(&d["total"]));
                let peak = self.detail_speed.iter().map(|p| p.0).max().unwrap_or(0);
                f.render_widget(Paragraph::new(format!("{}  {:.1}% of {}\nGID {gid}\nPeak {}/s   Esc closes", text(&d["status"]), percent(d), size(total), size(peak))), head);
                self.chart(f, graph, &self.detail_speed, if self.detail_speed.is_empty() { " no speed recorded ".into() } else { " speed ".into() });
                let mut lines: Vec<String> = d["files"].as_array().into_iter().flatten().map(|x| clean(&text(&x["path"]))).collect();
                if lines.is_empty() { lines = d["uris"].as_array().into_iter().flatten().map(|u| clean(&text(u))).collect(); }
                let error = text(d.get("errorMessage").unwrap_or(&d["error"]));
                if !error.is_empty() { lines.insert(0, format!("error: {}", clean(&error))); }
                f.render_widget(Paragraph::new(lines.join("\n")).wrap(Wrap { trim: false }), files);
            }
        }
    }
}

const HELP: &str = "Everywhere: s choose aria2 server, 1-5 or Tab switch page, ↑↓/jk move, T light/dark, q quit
Downloads: a add, space/p/r pause-resume, u/d/t reorder, x remove,
  Enter details and graph, P pause all, R resume all, C clear finished, g graph range
History: Enter details, r download again, / search, n/b page, C clear
Schedule: a add, x delete
aria2 options: Enter edit, / search, i description
Settings: Enter edit or toggle, t test channel, l notification log,
  n new bandwidth window, x delete window, w change password
  N new aria2 server, D remove the selected server
In forms: Tab next field, Ctrl+U clear, Enter submit, Esc cancel
  In a secret field, empty keeps the value and a single - erases it.";

pub async fn run(client: Client) -> Result<()> {
    let (tx, mut rx) = unbounded_channel();
    let keys = tx.clone();
    std::thread::spawn(move || loop {
        let msg = match event::read() {
            Ok(Event::Key(k)) if k.kind != KeyEventKind::Release => Msg::Key(k),
            Ok(Event::Paste(text)) => Msg::Paste(text),
            Ok(Event::Resize(..)) => Msg::Redraw,
            Ok(_) => continue,
            Err(_) => break,
        };
        if keys.send(msg).is_err() { break; }
    });
    let signed_in = client.signed_in();
    let mut app = App {
        client, servers: Vec::new(), tx, tab: 0, cursor: [0; 5], popup: Popup::None, snap: Value::Null,
        live: std::iter::repeat_n((0, 0), 180).collect(), sparks: HashMap::new(), range: 0, ranged: Vec::new(),
        history: Vec::new(), page: 0, search: String::new(), schedules: Vec::new(), options: Vec::new(), managed: false,
        filter: String::new(), settings: Value::Null, detail: Value::Null, detail_speed: Vec::new(),
        notice: (String::new(), false, Instant::now()), dark: std::env::var("ARIADECK_THEME").map_or(true, |t| t != "light"),
        events: None, quit: false,
    };
    // init() also installs a panic hook that restores the terminal.
    let mut terminal = ratatui::try_init()?;
    if signed_in {
        // Check the saved session before opening the event stream.
        match app.client.get("/settings").await {
            Ok(v) => { app.settings = v; app.connect(); app.load_servers(); }
            Err(e) => { app.say(format!("{e:#}"), true); app.login_form(); }
        }
    } else {
        app.login_form();
    }
    // Deliver a paste as one event where the terminal supports it.
    let _ = crossterm::execute!(std::io::stdout(), event::EnableBracketedPaste);
    let result = loop {
        if let Err(e) = terminal.draw(|f| app.draw(f)) { break Err(e.into()); }
        match tokio::time::timeout(Duration::from_secs(1), rx.recv()).await {
            Ok(Some(msg)) => {
                app.on(msg);
                // Handle everything queued before redrawing, so a long typed-in paste stays fast.
                while let Ok(more) = rx.try_recv() { app.on(more); }
            }
            Ok(None) => break Ok(()),
            Err(_) => {}
        }
        if app.quit { break Ok(()); }
    };
    let _ = crossterm::execute!(std::io::stdout(), event::DisableBracketedPaste);
    ratatui::restore();
    result
}
