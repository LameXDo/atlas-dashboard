//! Real stats from gumtune. Runs on its own thread so the window never waits
//! for the internet. Only reads: the one thing it ever sends is a request to
//! renew its own login.
use crate::{
    model::*,
    vault::{self, Login},
};
use serde_json::Value;
use std::{
    collections::HashMap,
    sync::mpsc::{Receiver, RecvTimeoutError, Sender},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const API: &str = "https://api.gumtune.net";
/// After this long without news, everything is loaded again anyway.
const FULL_EVERY: f64 = 30.0;
/// How long to stay quiet when gumtune says it is being asked too often.
const BUSY_WAIT: u64 = 60;
/// The hourly graph is large and changes slowly, so it is read less often.
const GRAPH_EVERY: f64 = 60.0;
pub const MAX_LOGINS: usize = 2;

pub fn unix_now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

#[derive(Clone, PartialEq, Debug)]
pub enum Status {
    Loading,
    Connected,
    /// Signed in, but Atlas has never sent stats for it.
    Empty,
    Unreachable,
    Expired,
}

#[derive(Clone, Debug)]
pub struct LoginInfo {
    pub user: String,
    pub name: String,
    pub status: Status,
}

pub enum Command {
    Add(Login),
    Remove(String),
    Refresh,
    Every(u32),
}

pub struct Update {
    pub logins: Vec<LoginInfo>,
    pub accounts: Vec<Account>,
    /// True when at least one account has new stats.
    pub fresh: bool,
    pub saved: bool,
}

#[derive(Debug, PartialEq)]
enum Fail {
    Network,
    Busy,
    Expired,
}

pub struct Api {
    base: String,
    agent: ureq::Agent,
}

impl Api {
    pub fn new(base: &str) -> Self {
        let mut agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(8))
            .timeout(Duration::from_secs(20))
            // A login must never follow a redirect to somewhere else.
            .redirects(0)
            .user_agent("stats-viewer/1.0");
        if let Ok(tls) = native_tls::TlsConnector::new() {
            agent = agent.tls_connector(std::sync::Arc::new(tls));
        }
        Self { base: base.to_owned(), agent: agent.build() }
    }

    /// Downloads a picture. Sends no login.
    pub fn picture(&self, path: &str) -> Option<Vec<u8>> {
        use std::io::Read;
        let r = self.agent.get(&format!("{}/{path}", self.base)).call().ok().filter(|r| r.status() == 200)?;
        let mut bytes = Vec::new();
        r.into_reader().take(2_000_000).read_to_end(&mut bytes).ok()?;
        Some(bytes)
    }

    fn read(response: Result<ureq::Response, ureq::Error>) -> Result<Value, Option<u16>> {
        match response {
            Ok(r) if r.status() == 200 => {
                let text = r.into_string().map_err(|_| None)?;
                serde_json::from_str(&text).map_err(|_| None)
            }
            Ok(r) => Err(Some(r.status())),
            Err(ureq::Error::Status(code, _)) => Err(Some(code)),
            Err(_) => Err(None),
        }
    }

    fn renew(&self, login: &mut Login) -> Result<(), Fail> {
        let body = serde_json::json!({ "refresh_token": login.refresh }).to_string();
        let sent = self.agent.post(&format!("{}/auth/refresh", self.base)).set("Content-Type", "application/json").send_string(&body);
        let v = Self::read(sent).map_err(|code| match code {
            Some(400 | 401 | 403 | 422) => Fail::Expired,
            Some(429) => Fail::Busy,
            _ => Fail::Network,
        })?;
        login.token = v["access_token"].as_str().ok_or(Fail::Network)?.to_owned();
        if let Some(next) = v["refresh_token"].as_str() {
            login.refresh = next.to_owned();
        }
        Ok(())
    }

    fn get(&self, login: &mut Login, path: &str) -> Result<Value, Fail> {
        let mut renewed = login.stale(unix_now());
        if renewed {
            self.renew(login)?;
        }
        loop {
            let auth = format!("Bearer {}", login.token);
            let sent = self.agent.get(&format!("{}{path}", self.base)).set("Authorization", &auth).call();
            match Self::read(sent) {
                Ok(v) => return Ok(v),
                Err(Some(401)) if !renewed => {
                    self.renew(login)?;
                    renewed = true;
                }
                Err(Some(401 | 403)) => return Err(Fail::Expired),
                Err(Some(429)) => return Err(Fail::Busy),
                Err(_) => return Err(Fail::Network),
            }
        }
    }
}

// ------------------------------------------------ Reading gumtune's answers

/// Text or number, whichever it was sent as.
fn text(v: &Value) -> String {
    v.as_str().map(str::to_owned).unwrap_or_else(|| if v.is_number() { v.to_string() } else { String::new() })
}

fn number(v: &Value) -> f64 {
    v.as_f64().or_else(|| v.as_str()?.parse().ok()).filter(|n| n.is_finite()).unwrap_or(0.0)
}

fn when(v: &Value) -> Option<f64> {
    let s = v.as_str()?;
    let utc = |s: &str| chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%.f").ok().map(|d| d.and_utc().timestamp());
    chrono::DateTime::parse_from_rfc3339(s).ok().map(|d| d.timestamp()).or_else(|| utc(s)).map(|t| t as f64)
}

fn id_number(id: &str) -> u64 {
    id.parse().unwrap_or_else(|_| {
        id.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
    })
}

fn last_seen(info: &Value, stats: &Value) -> f64 {
    let times = [when(&info["timestamp"]), when(&stats["timestamp"])];
    times.into_iter().flatten().fold(0.0, f64::max)
}

fn planter(v: &Value, seen: f64) -> Planter {
    let growth = v["percent_complete"].as_f64().map(|p| (p / 100.0).clamp(0.0, 1.0) as f32);
    let name = text(&v["name"]);
    Planter {
        name: name.strip_suffix(" Planter").unwrap_or(&name).to_owned(),
        field: text(&v["field"]),
        until: v["time_left_seconds"].as_f64().map(|left| seen + left.max(0.0)),
        growth,
    }
}

fn log(v: &Value) -> Option<Log> {
    let level = if matches!(v["log_level"].as_str(), Some("warning" | "warn" | "error" | "critical")) { Level::Warn } else { Level::Info };
    Some(Log { t: when(&v["timestamp"])?, level, text: text(&v["content"]).replace('\n', " ") })
}

/// Everything except the history, which the caller carries over.
fn account(slot: usize, info: &Value, stats: &Value, inventory: &Value, logs: &Value, now: f64) -> Account {
    let seen = last_seen(info, stats);
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let nectar = |n: &str| number(&stats[format!("nectar_{n}_seconds")]).max(0.0);
    let name = [&info["account_nickname"], &info["roblox_account_name"], &info["roblox_account_id"]]
        .into_iter()
        .map(text)
        .find(|n| !n.trim().is_empty())
        .unwrap_or_else(|| "Unnamed".into());
    let mut logs: Vec<Log> = list(logs).iter().filter_map(log).collect();
    logs.sort_by(|a, b| b.t.total_cmp(&a.t));
    Account {
        id: id_number(&text(&info["roblox_account_id"])),
        slot,
        username: name,
        state: State::after(now - seen),
        seen,
        since: seen - number(&stats["macro_uptime_seconds"]),
        rate: number(&stats["honey_per_hour"]),
        history: Vec::new(),
        planters: list(&stats["planter_states"]).iter().map(|p| planter(p, seen)).collect(),
        nectars: ["comforting", "motivating", "satisfying", "refreshing", "invigorating"].map(nectar),
        logs,
        details: crate::details::read(stats, inventory).into(),
        hour: None,
    }
}

/// Honey totals for the hour before the graph was made, one per minute.
fn graph_points(graph: &Value) -> Vec<(f64, f64)> {
    let end = number(&graph["time"]);
    if end <= 0.0 {
        return Vec::new();
    }
    let at = |minute: f64, v: &Value| (end - HOUR + minute * 60.0, number(v));
    let mut points: Vec<(f64, f64)> = match &graph["honey_values"] {
        Value::Object(m) => m.iter().filter_map(|(k, v)| Some(at(k.parse().ok()?, v))).collect(),
        Value::Array(a) => a.iter().enumerate().map(|(i, v)| at(i as f64, v)).collect(),
        _ => Vec::new(),
    };
    points.retain(|p| p.1 > 0.0);
    points.sort_by(|a, b| a.0.total_cmp(&b.0));
    points
}

/// Keeps showing the same Roblox account unless it stopped and another is running.
fn choose<'a>(list: &'a [Value], current: Option<u64>, now: f64) -> Option<&'a Value> {
    let seen = |v: &&Value| when(&v["timestamp"]).unwrap_or(0.0);
    let newest = list.iter().max_by(|a, b| seen(a).total_cmp(&seen(b)))?;
    let same = list.iter().find(|v| Some(id_number(&text(&v["roblox_account_id"]))) == current);
    match same {
        Some(v) if State::after(now - seen(&v)) != State::Offline || State::after(now - seen(&newest)) == State::Offline => Some(v),
        _ => Some(newest),
    }
}

// ------------------------------------------------------------------ History

const HISTORY: &str = "history.json";
type Saved = HashMap<String, Vec<(f64, f64)>>;

pub fn save_history(accounts: &[Account]) {
    let mut all = load_history();
    for a in accounts {
        all.insert(a.id.to_string(), a.history.iter().map(|s| (s.t.round(), s.honey)).collect());
    }
    let cutoff = unix_now() - DAY - HOUR;
    all.retain(|_, h| h.last().is_some_and(|p| p.0 > cutoff));
    if let Ok(bytes) = serde_json::to_vec(&all) {
        // Losing this only costs older graph data, so a failed write can wait.
        let _ = vault::write(HISTORY, &bytes);
    }
}

fn load_history() -> Saved {
    let read = || serde_json::from_slice(&std::fs::read(vault::folder().join(HISTORY)).ok()?).ok();
    read().unwrap_or_default()
}

// ------------------------------------------------------------------- Worker

struct Slot {
    login: Login,
    name: String,
    status: Status,
    account: Option<Account>,
    graph_at: f64,
    /// gumtune's time stamp of the stats we have, and when we loaded them.
    stamp: String,
    full_at: f64,
}

impl Slot {
    fn new(login: Login) -> Self {
        Self { login, name: String::new(), status: Status::Loading, account: None, graph_at: 0.0, stamp: String::new(), full_at: 0.0 }
    }

    /// Asks whether there is anything new, and only then loads it. True if it did.
    fn poll(&mut self, slot: usize, api: &Api, saved: &Saved) -> Result<bool, Fail> {
        let login = &mut self.login;
        if self.name.is_empty() {
            let me = api.get(login, "/auth/me")?;
            self.name = [&me["global_name"], &me["username"]].into_iter().map(text).find(|n| !n.is_empty()).unwrap_or_default();
        }
        let list = api.get(login, "/accounts")?;
        let now = unix_now();
        let current = self.account.as_ref().map(|a| a.id);
        let Some(info) = choose(list.as_array().map_or(&[], Vec::as_slice), current, now) else {
            self.status = Status::Empty;
            self.account = None;
            return Ok(false);
        };
        let id = text(&info["roblox_account_id"]);
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || "-_".contains(c)) {
            return Err(Fail::Network);
        }
        let stamp = text(&info["timestamp"]);
        if current == Some(id_number(&id)) && stamp == self.stamp && now - self.full_at < FULL_EVERY {
            self.status = Status::Connected;
            return Ok(false);
        }
        let stats = api.get(login, &format!("/macro-stats?roblox_account_id={id}"))?;
        // Inventory and logs are extra. If they fail, the old ones stay.
        let inventory = api.get(login, &format!("/inventory?roblox_account_id={id}"));
        let logs = api.get(login, &format!("/logs?roblox_account_id={id}"));
        for extra in [&inventory, &logs] {
            match extra {
                Err(Fail::Expired) => return Err(Fail::Expired),
                Err(Fail::Busy) => return Err(Fail::Busy),
                _ => {}
            }
        }
        let mut next = account(slot, info, &stats, inventory.as_ref().unwrap_or(&Value::Null), logs.as_ref().unwrap_or(&Value::Null), now);
        match self.account.take().filter(|a| a.id == next.id) {
            Some(old) => {
                next.history = old.history;
                next.hour = old.hour;
                if logs.is_err() {
                    next.logs = old.logs;
                }
                if inventory.is_err() {
                    let mut kept = (*next.details).clone();
                    kept.inventory = old.details.inventory.clone();
                    kept.changes = old.details.changes.clone();
                    next.details = kept.into();
                }
            }
            None => {
                self.graph_at = 0.0;
                next.record(saved.get(&next.id.to_string()).cloned().unwrap_or_default(), now);
            }
        }
        // The graph is extra, so the dashboard still works without it.
        if now - self.graph_at >= GRAPH_EVERY {
            if let Ok(graph) = api.get(login, &format!("/graph?roblox_account_id={id}")) {
                let totals = graph_points(&graph);
                next.hour = crate::hour::read(&graph, &totals).map(Into::into).or(next.hour);
                next.record(totals.into_iter().filter(|p| p.0 <= now), now);
                self.graph_at = now;
            }
        }
        if stats["honey"].is_number() {
            next.record([(now, number(&stats["honey"]))], now);
        }
        self.account = Some(next);
        self.status = Status::Connected;
        (self.stamp, self.full_at) = (stamp, now);
        Ok(true)
    }
}

/// Runs until the app closes its side of the channel.
pub fn run(logins: Vec<Login>, every: u32, commands: Receiver<Command>, updates: Sender<Update>, wake: impl Fn()) {
    #[cfg(not(feature = "shots"))]
    let base = API.to_owned();
    #[cfg(feature = "shots")]
    let base = std::env::var("ATLAS_API").unwrap_or_else(|_| API.to_owned());
    run_at(&base, logins, every, commands, updates, wake, vault::save);
}

fn run_at(
    base: &str,
    logins: Vec<Login>,
    mut every: u32,
    commands: Receiver<Command>,
    updates: Sender<Update>,
    wake: impl Fn(),
    keep: impl Fn(&[Login]) -> bool,
) {
    let api = Api::new(base);
    let history = load_history();
    let mut slots: Vec<Slot> = logins.into_iter().map(Slot::new).collect();
    let mut saved = true;
    loop {
        let before: Vec<String> = slots.iter().map(|s| s.login.refresh.clone() + &s.login.token).collect();
        let (mut fresh, mut busy) = (false, false);
        for (i, slot) in slots.iter_mut().enumerate() {
            if slot.status == Status::Expired {
                continue;
            }
            match slot.poll(i, &api, &history) {
                Ok(new) => fresh |= new,
                Err(Fail::Busy) => busy = true,
                Err(Fail::Network) => slot.status = Status::Unreachable,
                Err(Fail::Expired) => slot.status = Status::Expired,
            }
        }
        let after: Vec<Login> = slots.iter().map(|s| s.login.clone()).collect();
        if !saved || after.iter().zip(&before).any(|(l, b)| l.refresh.clone() + &l.token != *b) {
            saved = keep(&after);
        }
        let info = |s: &Slot| LoginInfo { user: s.login.user.clone(), name: s.name.clone(), status: s.status.clone() };
        let update = Update {
            logins: slots.iter().map(info).collect(),
            accounts: slots.iter().filter_map(|s| s.account.clone()).collect(),
            fresh,
            saved,
        };
        if updates.send(update).is_err() {
            return;
        }
        wake();

        let next = std::time::Instant::now() + Duration::from_secs(if busy { BUSY_WAIT } else { every.max(5) as u64 });
        loop {
            match commands.recv_timeout(next.saturating_duration_since(std::time::Instant::now())) {
                Ok(Command::Add(login)) => {
                    if let Some(s) = slots.iter_mut().find(|s| s.login.user == login.user) {
                        (s.login, s.status) = (login, Status::Loading);
                    } else if slots.len() < MAX_LOGINS {
                        slots.push(Slot::new(login));
                    }
                    saved = false;
                }
                Ok(Command::Remove(user)) => {
                    slots.retain(|s| s.login.user != user);
                    for (i, s) in slots.iter_mut().enumerate() {
                        if let Some(a) = &mut s.account {
                            a.slot = i;
                        }
                    }
                    saved = keep(&slots.iter().map(|s| s.login.clone()).collect::<Vec<_>>());
                }
                Ok(Command::Refresh) if busy => continue,
                Ok(Command::Refresh) => slots.iter_mut().for_each(|s| s.full_at = 0.0),
                Err(RecvTimeoutError::Timeout) => {}
                Ok(Command::Every(secs)) => {
                    every = secs;
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::TcpListener,
        sync::{mpsc, Arc, Mutex},
    };

    #[test]
    fn reads_stats_logs_and_planters() {
        let info = json!({"roblox_account_id":"42","roblox_account_name":"Bee","account_nickname":null,"timestamp":"2026-01-01T00:00:00Z"});
        let stats = json!({"honey":130800124107683u64,"honey_per_hour":5.0,"macro_uptime_seconds":600,"nectar_comforting_seconds":74781,
            "planter_states":[{"name":"Blue Clay Planter","field":"Stump Field","time_left_seconds":0,"percent_complete":null},
                              {"name":"Petal Planter","field":"Rose Field","time_left_seconds":90,"percent_complete":40}]});
        let logs = json!([{"content":"old","log_level":"info","timestamp":"2025-12-31T23:00:00Z"},
                          {"content":"bad","log_level":"warning","timestamp":"2025-12-31T23:30:00.5"}]);
        let t = 1767225600.0;
        let a = account(1, &info, &stats, &json!({"inventory":{"Treat":5}}), &logs, t + 60.0);
        assert_eq!((a.id, a.slot, a.username.as_str(), a.state, a.since), (42, 1, "Bee", State::Online, t - 600.0));
        assert_eq!(a.planters[0].name, "Blue Clay");
        assert!(a.planters[0].ready(t) && !a.planters[1].ready(t + 89.0) && a.planters[1].ready(t + 90.0));
        assert_eq!(a.nectars[0], 74781.0);
        assert_eq!(a.details.inventory[0], ("Treat".to_owned(), 5.0));
        assert_eq!((a.logs[0].text.as_str(), a.logs[0].level), ("bad", Level::Warn));

        let idle = account(0, &info, &stats, &json!({}), &logs, t + 660.0);
        assert_eq!((idle.state, idle.seen - idle.since), (State::Idle, 600.0));

        let quiet = account(0, &info, &json!({"planter_states":{}}), &json!([]), &json!({}), t + 1000.0);
        assert!(quiet.state == State::Offline && quiet.planters.is_empty() && quiet.seen == t);
    }

    #[test]
    fn graph_minutes_become_times() {
        let g = json!({"time":7200,"honey_values":{"60":30.0,"0":10.0,"2":20.0}});
        assert_eq!(graph_points(&g), [(3600.0, 10.0), (3720.0, 20.0), (7200.0, 30.0)]);
        assert!(graph_points(&json!({})).is_empty());
    }

    #[test]
    fn sticks_with_the_account_that_is_running() {
        let list = [json!({"roblox_account_id":"1","timestamp":"2026-01-01T00:00:00Z"}), json!({"roblox_account_id":"2","timestamp":"2026-01-01T00:01:00Z"})];
        let t = 1767225600.0;
        let id = |v: Option<&Value>| text(&v.unwrap()["roblox_account_id"]);
        assert_eq!(id(choose(&list, None, t + 60.0)), "2");
        assert_eq!(id(choose(&list, Some(1), t + 60.0)), "1");
        assert_eq!(id(choose(&list, Some(1), t + 920.0)), "2");
        assert!(choose(&[], None, t).is_none());
    }

    /// Answers like gumtune: only accepts the renewed token.
    fn fake_gumtune() -> (String, Arc<Mutex<Vec<String>>>) {
        let good = vault::tests::fake("7", 4_000_000_000);
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let list = seen.clone();
        let now = chrono::DateTime::from_timestamp(unix_now() as i64, 0).unwrap().to_rfc3339();
        std::thread::spawn(move || {
            for stream in server.incoming() {
                let mut stream = stream.unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let (mut first, mut auth, mut len) = (String::new(), String::new(), 0);
                reader.read_line(&mut first).unwrap();
                loop {
                    let mut h = String::new();
                    if reader.read_line(&mut h).unwrap() == 0 || h.trim().is_empty() {
                        break;
                    }
                    let (k, v) = h.split_once(':').unwrap();
                    match k.to_ascii_lowercase().as_str() {
                        "authorization" => auth = v.trim().to_owned(),
                        "content-length" => len = v.trim().parse().unwrap(),
                        _ => {}
                    }
                }
                let mut body = vec![0; len];
                reader.read_exact(&mut body).unwrap();
                let what = first.rsplit_once(' ').unwrap().0.to_owned();
                list.lock().unwrap().push(what.clone());
                let path = what.split([' ', '?']).nth(1).unwrap();
                let (code, reply) = if path == "/auth/refresh" {
                    if String::from_utf8_lossy(&body).contains(&vault::tests::fake("9", 4_100_000_000)) {
                        (401, json!({}))
                    } else {
                        (200, json!({"access_token": good, "refresh_token": vault::tests::fake("7", 4_200_000_000)}))
                    }
                } else if auth != format!("Bearer {good}") {
                    (401, json!({}))
                } else {
                    (200, match path {
                        "/auth/me" => json!({"global_name":"Tester"}),
                        "/accounts" => json!([{"roblox_account_id":"42","roblox_account_name":"Bee","timestamp":now}]),
                        "/macro-stats" => json!({"honey":5000,"honey_per_hour":60,"macro_uptime_seconds":60}),
                        "/graph" => json!({"time":unix_now() - 60.0,"honey_values":{"0":1000,"30":2500,"60":4000}}),
                        _ => json!([]),
                    })
                };
                let reply = reply.to_string();
                write!(stream, "HTTP/1.1 {code} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}", reply.len()).unwrap();
            }
        });
        (base, seen)
    }

    #[test]
    fn renews_the_login_loads_stats_and_only_reads() {
        let (base, seen) = fake_gumtune();
        let rejected = Login { user: "7".into(), token: vault::tests::fake("7", 4_000_000_001), refresh: vault::tests::fake("7", 4_100_000_000) };
        let expired = Login { user: "9".into(), token: String::new(), refresh: vault::tests::fake("9", 4_100_000_000) };
        let (commands, inbox) = mpsc::channel();
        let (outbox, updates) = mpsc::channel();
        let kept = Arc::new(Mutex::new(Vec::new()));
        let store = kept.clone();
        std::thread::spawn(move || {
            let keep = move |l: &[Login]| {
                *store.lock().unwrap() = l.to_vec();
                true
            };
            run_at(&base, vec![rejected, expired], 60, inbox, outbox, || (), keep)
        });
        let u = updates.recv_timeout(Duration::from_secs(20)).unwrap();
        assert_eq!((&u.logins[0].status, u.logins[0].name.as_str()), (&Status::Connected, "Tester"));
        assert_eq!(u.logins[1].status, Status::Expired);
        assert_eq!(u.accounts.len(), 1);
        assert_eq!(u.accounts[0].honey(), 5000.0);
        assert_eq!(u.accounts[0].earned(0.0), 4000.0);
        assert_eq!(kept.lock().unwrap()[0].refresh, vault::tests::fake("7", 4_200_000_000), "the renewed login is kept");

        // Nothing new was sent, so only the short question goes out.
        let asked = seen.lock().unwrap().len();
        commands.send(Command::Every(5)).unwrap();
        let u = updates.recv_timeout(Duration::from_secs(20)).unwrap();
        assert!(!u.fresh && u.accounts.len() == 1);
        assert_eq!(seen.lock().unwrap()[asked..], ["GET /accounts"]);

        commands.send(Command::Remove("7".into())).unwrap();
        let u = updates.recv_timeout(Duration::from_secs(20)).unwrap();
        assert!(u.accounts.is_empty() && u.logins.len() == 1);
        assert_eq!(kept.lock().unwrap().len(), 1);
        assert!(seen.lock().unwrap().iter().all(|r| r.starts_with("GET ") || r == "POST /auth/refresh"));
    }

    /// Needs the internet: `cargo test -- --ignored`. Uses a made-up login.
    #[test]
    #[ignore]
    fn the_real_server_answers() {
        let sent = |token: &str| {
            let auth = format!("Bearer {token}");
            Api::read(Api::new(API).agent.get(&format!("{API}/accounts")).set("Authorization", &auth).call())
        };
        assert_eq!(sent(&vault::tests::fake("7", 4_000_000_000)), Err(Some(401)));
        let mut login = Login { user: "7".into(), token: String::new(), refresh: vault::tests::fake("7", 4_000_000_000) };
        assert_eq!(Api::new(API).renew(&mut login), Err(Fail::Expired));
    }

    #[test]
    fn an_unreachable_server_is_not_an_expired_login() {
        let api = Api::new("http://127.0.0.1:1");
        let mut login = Login { user: "7".into(), token: String::new(), refresh: vault::tests::fake("7", 4_000_000_000) };
        assert_eq!(api.get(&mut login, "/accounts"), Err(Fail::Network));
    }
}
