//! A battery-backed power supply (UPS), read from a NUT server on the network, and an orderly
//! shutdown of the chosen machines before the battery runs out. Hub only.
//!
//! Settings are in `data_dir/ups.json` (0600). Nothing runs until it is turned on; then one
//! short question every [`EVERY`] seconds. Not reaching the UPS is reported but never shuts
//! anything down: only the UPS itself saying "on battery" does.

use std::{path::PathBuf, time::Duration};

use axum::{Json, extract::State};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpStream,
    sync::Mutex,
};

use crate::{
    AppState,
    error::{AppError, AppResult},
    monitor::{
        human_duration,
        notify::{Alert, Event, MASK},
        now,
    },
    nodes::LOCAL,
};

const EVERY: u64 = 15;
/// How long a machine gets to go down before the next one is told to.
const STEP_WAIT: Duration = Duration::from_secs(90);
/// Without an answer for this long, a message goes out.
const LOST_AFTER: i64 = 120;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub enabled: bool,
    pub host: String,
    pub port: u16,
    /// Name of the UPS on the NUT server.
    pub ups: String,
    pub username: String,
    pub password: String,
    /// Shut down after this many minutes on battery; 0 = don't go by time.
    pub minutes: u32,
    /// Shut down when the battery is at or below this percentage; 0 = don't go by charge.
    pub charge: u8,
    /// Machine ids in the order they go down. Empty: only messages. The hub always goes last.
    pub machines: Vec<String>,
    pub notifiers: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: false,
            host: "127.0.0.1".into(),
            port: 3493,
            ups: "ups".into(),
            username: String::new(),
            password: String::new(),
            minutes: 5,
            charge: 40,
            machines: vec![],
            notifiers: vec![],
        }
    }
}

impl Settings {
    fn validate(&mut self) -> Result<(), String> {
        self.host = self.host.trim().into();
        let plain = |s: &str, extra: &str| s.chars().all(|c| c.is_ascii_alphanumeric() || extra.contains(c));
        if self.host.is_empty() || self.host.len() > 253 || !plain(&self.host, ".-:") || self.port == 0 {
            return Err("The address of the NUT server is not valid.".into());
        }
        if self.ups.is_empty() || self.ups.len() > 64 || !plain(&self.ups, "._-") {
            return Err("The name of the UPS is not valid.".into());
        }
        // They become part of a line-based protocol.
        for s in [&self.username, &self.password] {
            if s.len() > 128
                || s.chars()
                    .any(|c| c.is_control() || c.is_whitespace() || c == '"' || c == '\\')
            {
                return Err("User name and password can't contain spaces, quotes or backslashes.".into());
            }
        }
        if self.minutes > 240 || self.charge > 95 {
            return Err("Use at most 240 minutes and 95 percent.".into());
        }
        if !self.machines.is_empty() && self.minutes == 0 && self.charge == 0 {
            return Err("Choose when to shut down: after some minutes, at some charge, or both.".into());
        }
        if self.machines.len() > 100 {
            return Err("too many machines".into());
        }
        let mut seen = std::collections::HashSet::new();
        self.machines.retain(|m| seen.insert(m.clone()));
        // The hub gives the orders, so it stays until everyone else is down.
        self.machines.sort_by_key(|m| m == LOCAL);
        Ok(())
    }
}

/// What the UPS says.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Reading {
    /// NUT's words: `OL` on line, `OB` on battery, `LB` low battery, `CHRG` charging, ...
    pub status: String,
    pub charge: Option<f64>,
    /// Seconds the battery lasts at this load.
    pub runtime: Option<f64>,
    pub load: Option<f64>,
    pub model: String,
}

impl Reading {
    fn has(&self, flag: &str) -> bool {
        self.status.split_whitespace().any(|w| w == flag)
    }
    fn on_battery(&self) -> bool {
        self.has("OB")
    }
}

/// Why the machines go down now, if they should.
#[derive(Debug, PartialEq)]
enum Reason {
    Low,
    Time,
    Charge,
}

fn due(s: &Settings, r: &Reading, since: i64, t: i64) -> Option<Reason> {
    if !r.on_battery() || s.machines.is_empty() {
        return None;
    }
    if r.has("LB") || r.has("FSD") {
        return Some(Reason::Low);
    }
    if s.charge > 0 && r.charge.is_some_and(|c| c <= f64::from(s.charge)) {
        return Some(Reason::Charge);
    }
    (s.minutes > 0 && t - since >= i64::from(s.minutes) * 60).then_some(Reason::Time)
}

#[derive(Default)]
struct Live {
    reading: Option<Reading>,
    error: Option<String>,
    checked: i64,
    battery_since: Option<i64>,
    lost_since: Option<i64>,
    lost_said: bool,
    /// The machines were shut down in this power cut; not again until power is back.
    done: bool,
}

pub struct Ups {
    path: PathBuf,
    settings: Mutex<Settings>,
    live: Mutex<Live>,
    changed: tokio::sync::Notify,
}

impl Ups {
    pub fn load(data_dir: &std::path::Path) -> anyhow::Result<Self> {
        let path = data_dir.join("ups.json");
        let settings = match std::fs::read(&path) {
            Ok(b) => serde_json::from_slice(&b)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Settings::default(),
            Err(e) => return Err(e.into()),
        };
        Ok(Self {
            path,
            settings: Mutex::new(settings),
            live: Mutex::default(),
            changed: Default::default(),
        })
    }
}

type Nut = BufReader<tokio::io::Take<tokio::net::tcp::OwnedReadHalf>>;

/// One question, one line back. Names in answers are quoted by NUT.
async fn line(rx: &mut Nut) -> Result<String, String> {
    let mut s = String::new();
    let n = rx.read_line(&mut s).await.map_err(|e| e.to_string())?;
    if n == 0 {
        return Err("the NUT server closed the connection".into());
    }
    match s.trim_end().strip_prefix("ERR ") {
        Some("ACCESS-DENIED") => {
            Err("the NUT server refused access. Check user name, password and which addresses it allows".into())
        }
        Some("UNKNOWN-UPS") => Err("the NUT server does not know a UPS with that name".into()),
        Some(e) => Err(format!("the NUT server answered {e}")),
        None => Ok(s.trim_end().to_owned()),
    }
}

/// The value in `VAR ups name "value"`. Anything else is no answer to the question.
fn value<'a>(line: &'a str, ups: &str, name: &str) -> Option<&'a str> {
    line.strip_prefix("VAR ")?
        .strip_prefix(ups)?
        .strip_prefix(' ')?
        .strip_prefix(name)?
        .strip_prefix(" \"")?
        .strip_suffix('"')
}

/// Reads the UPS; also the names of all of them when `list` is set.
async fn ask(s: &Settings, list: bool) -> Result<(Reading, Vec<String>), String> {
    let talk = async {
        let conn = TcpStream::connect((s.host.as_str(), s.port))
            .await
            .map_err(|e| format!("no connection to {}:{} ({e})", s.host, s.port))?;
        let (rx, mut tx) = conn.into_split();
        let mut rx = BufReader::new(rx.take(64 * 1024));
        let say = async |tx: &mut tokio::net::tcp::OwnedWriteHalf, text: String| {
            tx.write_all(text.as_bytes()).await.map_err(|e| e.to_string())
        };
        if !s.username.is_empty() {
            say(&mut tx, format!("USERNAME {}\n", s.username)).await?;
            line(&mut rx).await?;
            say(&mut tx, format!("PASSWORD {}\n", s.password)).await?;
            line(&mut rx).await?;
        }
        let mut names = vec![];
        if list {
            say(&mut tx, "LIST UPS\n".into()).await?;
            loop {
                let l = line(&mut rx).await?;
                if l.starts_with("END") {
                    break;
                }
                if let Some(rest) = l.strip_prefix("UPS ") {
                    names.extend(rest.split_whitespace().next().map(str::to_owned));
                }
            }
        }
        let ups = &s.ups;
        say(&mut tx, format!("GET VAR {ups} ups.status\n")).await?;
        let status = line(&mut rx).await.map_err(|e| {
            if names.is_empty() {
                e
            } else {
                format!("{e}. It knows: {}", names.join(", "))
            }
        })?;
        let mut r = Reading {
            status: value(&status, ups, "ups.status")
                .ok_or("the NUT server sent an answer Nexus does not understand")?
                .to_owned(),
            ..Default::default()
        };
        // Not every UPS knows all of these; an error for one is no error.
        for name in ["battery.charge", "battery.runtime", "ups.load", "ups.model"] {
            say(&mut tx, format!("GET VAR {ups} {name}\n")).await?;
            let Ok(l) = line(&mut rx).await else { continue };
            let Some(v) = value(&l, ups, name) else { break };
            let n = v.parse::<f64>().ok().filter(|n| n.is_finite());
            match name {
                "battery.charge" => r.charge = n,
                "battery.runtime" => r.runtime = n,
                "ups.load" => r.load = n,
                _ => r.model = v.chars().take(80).collect(),
            }
        }
        let _ = tx.write_all(b"LOGOUT\n").await;
        Ok((r, names))
    };
    tokio::time::timeout(Duration::from_secs(8), talk)
        .await
        .unwrap_or_else(|_| Err("the NUT server did not answer in time".into()))
}

async fn say(st: &AppState, s: &Settings, event: Event, title: String, message: String) {
    tracing::warn!("UPS: {title}");
    let store = st.monitoring.store.read().await;
    let notifiers: Vec<_> = store
        .notifiers
        .iter()
        .filter(|n| s.notifiers.contains(&n.id))
        .cloned()
        .collect();
    drop(store);
    let alert = Alert {
        event,
        monitor_id: String::new(),
        monitor: title,
        kind: "ups",
        target: s.ups.clone(),
        message,
        time: now(),
    };
    st.monitoring.notify(st, &notifiers, alert);
}

pub fn start(state: &AppState) {
    let st = state.clone();
    tokio::spawn(async move {
        loop {
            let s = st.ups.settings.lock().await.clone();
            if !s.enabled {
                st.ups.changed.notified().await;
                continue;
            }
            check(&st, &s).await;
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(EVERY)) => {}
                _ = st.ups.changed.notified() => {}
            }
        }
    });
}

async fn check(st: &AppState, s: &Settings) {
    let answer = ask(s, false).await;
    let t = now();
    let mut live = st.ups.live.lock().await;
    live.checked = t;
    let r = match answer {
        Ok((r, _)) => r,
        Err(e) => {
            let since = *live.lost_since.get_or_insert(t);
            live.error = Some(e.clone());
            if t - since >= LOST_AFTER && !live.lost_said {
                live.lost_said = true;
                drop(live);
                let title = tr!("⚠️ The UPS can't be read", "⚠️ Die USV ist nicht erreichbar");
                let text = tr!(
                    "{e}. Until it answers again, Nexus can't shut machines down in a power cut.",
                    "{e}. Bis sie wieder antwortet, kann Nexus bei Stromausfall nichts herunterfahren."
                );
                say(st, s, Event::Warning, title, text).await;
            }
            return;
        }
    };
    live.error = None;
    live.lost_since = None;
    let back_in_touch = std::mem::take(&mut live.lost_said);
    let before = live.battery_since;
    let battery = r.on_battery();
    let since = if battery { Some(before.unwrap_or(t)) } else { None };
    live.battery_since = since;
    live.reading = Some(r.clone());
    if !battery {
        live.done = false;
    }
    let shut = !live.done && since.is_some_and(|b| due(s, &r, b, t).is_some());
    if shut {
        live.done = true;
    }
    drop(live);

    if back_in_touch {
        let title = tr!("✅ The UPS answers again", "✅ Die USV antwortet wieder");
        say(st, s, Event::Notice, title, String::new()).await;
    }
    match (before, since) {
        (None, Some(_)) => {
            let title = tr!(
                "🔌 Power cut: running on battery",
                "🔌 Stromausfall: Betrieb über Batterie"
            );
            say(st, s, Event::Warning, title, battery_text(&r)).await;
        }
        (Some(b), None) => {
            let title = tr!("✅ The power is back", "✅ Der Strom ist wieder da");
            let text = tr!("It was gone for {}.", "Er war {} weg.", human_duration(t - b));
            say(st, s, Event::Notice, title, text).await;
        }
        _ => {}
    }
    if shut {
        shut_down(st, s, &r).await;
    }
}

fn battery_text(r: &Reading) -> String {
    let mut parts = vec![];
    if let Some(c) = r.charge {
        parts.push(tr!("battery at {c:.0}%", "Batterie bei {c:.0} %"));
    }
    if let Some(s) = r.runtime {
        let left = human_duration(s as i64);
        parts.push(tr!("lasts about {left}", "reicht etwa {left}"));
    }
    parts.join(", ")
}

/// Tells the machines to go down, one after the other. Looks at the UPS before each: when the
/// power is back, the rest stay on.
async fn shut_down(st: &AppState, s: &Settings, r: &Reading) {
    let mut names = vec![];
    for id in &s.machines {
        names.push(match id == LOCAL {
            true => st.cfg.display_name(),
            false => st.registry.get(id).await.map_or_else(|| id.clone(), |n| n.name),
        });
    }
    let title = tr!(
        "🪫 Shutting down before the battery is empty",
        "🪫 Herunterfahren, bevor die Batterie leer ist"
    );
    let text = format!("{}\n{}", names.join(", "), battery_text(r));
    say(st, s, Event::Warning, title, text).await;

    let mut failed = vec![];
    for (i, (id, name)) in s.machines.iter().zip(&names).enumerate() {
        if i > 0
            && let Ok((r, _)) = ask(s, false).await
            && !r.on_battery()
        {
            let title = tr!(
                "✅ The power is back, shutdown stopped",
                "✅ Strom wieder da, Herunterfahren gestoppt"
            );
            let text = tr!("Already off: {}", "Schon aus: {}", names[..i].join(", "));
            say(st, s, Event::Notice, title, text).await;
            return;
        }
        if id == LOCAL {
            // Let the last messages go out.
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
        if let Err(e) = power_off(st, id).await {
            tracing::error!(machine = %name, "shutdown failed: {e}");
            failed.push(format!("{name}: {e}"));
        }
    }
    if !failed.is_empty() {
        let title = tr!(
            "⚠️ Not every machine could be shut down",
            "⚠️ Nicht jedes Gerät ließ sich herunterfahren"
        );
        say(st, s, Event::Warning, title, failed.join("\n")).await;
    }
}

async fn power_off(st: &AppState, id: &str) -> Result<(), String> {
    if id == LOCAL {
        let action = axum::extract::Path("shutdown".to_owned());
        return crate::power::power(State(st.clone()), action)
            .await
            .map(|_| ())
            .map_err(|e| e.1);
    }
    let node = st.registry.get(id).await.ok_or("no longer added to Nexus")?;
    let res = st
        .http
        .post(format!("{}/api/v1/power/shutdown", node.url))
        .bearer_auth(&node.token)
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .map_err(|_| "does not answer".to_owned())?;
    match res.status().as_u16() {
        403 => return Err("power control is off there (features.power)".into()),
        s if !(200..300).contains(&s) => return Err(format!("answered {s}")),
        _ => {}
    }
    // The next one may depend on nothing here still writing to it (a NAS), so wait.
    let start = tokio::time::Instant::now();
    while start.elapsed() < STEP_WAIT {
        tokio::time::sleep(Duration::from_secs(3)).await;
        let up = st
            .http
            .get(format!("{}/api/v1/info", node.url))
            .timeout(Duration::from_secs(3))
            .send()
            .await
            .is_ok();
        if !up {
            break;
        }
    }
    Ok(())
}

// ---- API ----

/// `GET /api/ups`
pub async fn get(State(st): State<AppState>) -> Json<Value> {
    let mut s = st.ups.settings.lock().await.clone();
    if !s.password.is_empty() {
        s.password = MASK.into();
    }
    let live = st.ups.live.lock().await;
    let on = s.enabled;
    Json(json!({
        "settings": s,
        "reading": live.reading.as_ref().filter(|_| on),
        "error": live.error.as_ref().filter(|_| on),
        "checked": (on && live.checked > 0).then_some(live.checked),
        "battery_since": live.battery_since.filter(|_| on),
        "power": st.cfg.features.power,
    }))
}

/// The stored password goes only to the server it was entered for.
fn keep_password(s: &mut Settings, old: &Settings) -> Result<(), String> {
    if s.password == MASK {
        if (&s.host, s.port, &s.username) != (&old.host, old.port, &old.username) {
            return Err("Enter the password again for the new address.".into());
        }
        s.password.clone_from(&old.password);
    }
    s.validate()
}

/// `PUT /api/ups`
pub async fn put(State(st): State<AppState>, Json(mut s): Json<Settings>) -> AppResult<Json<Value>> {
    {
        let mut cur = st.ups.settings.lock().await;
        keep_password(&mut s, &cur).map_err(AppError::bad_request)?;
        crate::manage::write_private(
            &st.ups.path,
            &serde_json::to_vec_pretty(&s).map_err(anyhow::Error::from)?,
        )
        .await?;
        *cur = s;
        *st.ups.live.lock().await = Live::default();
    }
    st.ups.changed.notify_one();
    Ok(get(State(st)).await)
}

/// `POST /api/ups/test`: reads the UPS once with unsaved settings. Shuts nothing down.
pub async fn test(State(st): State<AppState>, Json(mut s): Json<Settings>) -> AppResult<Json<Value>> {
    let old = st.ups.settings.lock().await.clone();
    keep_password(&mut s, &old).map_err(AppError::bad_request)?;
    let (reading, names) = ask(&s, true).await.map_err(AppError::bad_request)?;
    Ok(Json(json!({ "reading": reading, "names": names })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reading(status: &str, charge: f64) -> Reading {
        Reading {
            status: status.into(),
            charge: Some(charge),
            ..Default::default()
        }
    }

    #[test]
    fn when_to_shut_down() {
        let s = Settings {
            machines: vec!["nas".into()],
            ..Default::default()
        };
        assert_eq!(due(&s, &reading("OB DISCHRG", 90.0), 0, 299), None);
        assert_eq!(due(&s, &reading("OB DISCHRG", 90.0), 0, 300), Some(Reason::Time));
        assert_eq!(due(&s, &reading("OB DISCHRG", 40.0), 0, 10), Some(Reason::Charge));
        assert_eq!(due(&s, &reading("OB LB", 90.0), 0, 0), Some(Reason::Low));
        // An old battery that reports low while the power is on is no power cut.
        assert_eq!(due(&s, &reading("OL LB CHRG", 5.0), 0, 9999), None);
        assert_eq!(due(&s, &reading("", 5.0), 0, 9999), None);
        let only_messages = Settings::default();
        assert_eq!(due(&only_messages, &reading("OB LB", 1.0), 0, 9999), None);
        let by_charge = Settings { minutes: 0, ..s };
        assert_eq!(due(&by_charge, &reading("OB", 90.0), 0, 9999), None);
    }

    #[test]
    fn settings_are_checked_and_the_hub_goes_last() {
        let mut s = Settings {
            machines: vec![LOCAL.into(), "nas".into(), "pi".into(), "nas".into()],
            ..Default::default()
        };
        s.validate().unwrap();
        assert_eq!(s.machines, ["nas", "pi", LOCAL]);
        for bad in [
            Settings {
                ups: "ups\nFSD ups".into(),
                ..s.clone()
            },
            Settings {
                password: "a\nb".into(),
                ..s.clone()
            },
            Settings {
                host: "a b".into(),
                ..s.clone()
            },
            Settings {
                minutes: 0,
                charge: 0,
                ..s.clone()
            },
        ] {
            assert!(bad.clone().validate().is_err(), "{bad:?}");
        }
        let old = Settings {
            password: "secret".into(),
            ..s.clone()
        };
        let mut moved = Settings {
            password: MASK.into(),
            host: "other".into(),
            ..s.clone()
        };
        assert!(keep_password(&mut moved, &old).is_err());
        let mut same = Settings {
            password: MASK.into(),
            ..s
        };
        keep_password(&mut same, &old).unwrap();
        assert_eq!(same.password, "secret");
    }

    #[tokio::test]
    async fn talks_to_a_nut_server() {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        tokio::spawn(async move {
            loop {
                let (c, _) = l.accept().await.unwrap();
                let (rx, mut tx) = c.into_split();
                let mut lines = BufReader::new(rx).lines();
                while let Ok(Some(q)) = lines.next_line().await {
                    let a = match q.as_str() {
                        "LIST UPS" => "BEGIN LIST UPS\nUPS eaton \"Rack\"\nEND LIST UPS",
                        "GET VAR eaton ups.status" => "VAR eaton ups.status \"OB DISCHRG\"",
                        "GET VAR eaton battery.charge" => "VAR eaton battery.charge \"73\"",
                        "GET VAR eaton battery.runtime" => "VAR eaton battery.runtime \"1260\"",
                        "GET VAR eaton ups.model" => "VAR eaton ups.model \"Ellipse PRO 650\"",
                        "GET VAR eaton ups.load" => "ERR VAR-NOT-SUPPORTED",
                        _ => "ERR UNKNOWN-UPS",
                    };
                    let _ = tx.write_all(format!("{a}\n").as_bytes()).await;
                }
            }
        });
        let mut s = Settings {
            port,
            ups: "eaton".into(),
            ..Default::default()
        };
        let (r, names) = ask(&s, true).await.unwrap();
        assert!(r.on_battery());
        assert_eq!(
            (r.charge, r.runtime, r.load, r.model.as_str()),
            (Some(73.0), Some(1260.0), None, "Ellipse PRO 650")
        );
        assert_eq!(names, ["eaton"]);
        s.ups = "ups".into();
        assert!(ask(&s, true).await.unwrap_err().ends_with("It knows: eaton"));
    }
}
