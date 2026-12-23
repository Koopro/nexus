//! Alert sources that need a memory between checks: restart loops, new devices on the network
//! and values from plugins.

use std::{
    collections::{BTreeMap, HashMap},
    path::PathBuf,
};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Ctr, Level, Metric};
use crate::{AppState, discovery::NetworkMap, health::Status, nodes::LOCAL, services::Service};

/// This many starts within [`LOOP_WINDOW`] count as a loop.
const LOOP_STARTS: usize = 4;
const LOOP_WINDOW: i64 = 15 * 60;
/// Running this long without a restart ends the alert.
const LOOP_CALM: i64 = 5 * 60;

/// Recent starts per (machine, container), as seen by the check every 30 seconds.
#[derive(Default)]
pub struct Restarts(HashMap<(String, String), Vec<i64>>);

/// Docker is restarting the container right now, or started it since the last check.
fn just_started(c: &Ctr) -> bool {
    if c.state == "restarting" {
        return true;
    }
    let Some(up) = c.status.strip_prefix("Up ") else {
        return false;
    };
    up.starts_with("Less than a second")
        || up
            .split_once(" second")
            .and_then(|(n, _)| n.parse::<u32>().ok())
            .is_some_and(|n| n < 30)
}

impl Restarts {
    pub fn observe(&mut self, machine: &str, containers: &[Ctr], t: i64) {
        self.0
            .retain(|(m, n), _| m != machine || containers.iter().any(|c| &c.name == n));
        for c in containers {
            let key = (machine.to_owned(), c.name.clone());
            if just_started(c) {
                self.0.entry(key).or_default().push(t);
            } else if let Some(seen) = self.0.get_mut(&key) {
                seen.retain(|s| t - s <= LOOP_WINDOW);
                if seen.is_empty() {
                    self.0.remove(&key);
                }
            }
        }
    }

    pub fn level(&self, machine: &str, c: &Ctr, t: i64) -> (Level, usize) {
        let seen = self.0.get(&(machine.to_owned(), c.name.clone()));
        let recent = |within: i64| seen.map_or(0, |s| s.iter().filter(|x| t - **x <= within).count());
        let n = recent(LOOP_WINDOW);
        let level = if c.state == "running" && recent(LOOP_CALM) == 0 {
            Level::Clear
        } else if n >= LOOP_STARTS {
            Level::Breached
        } else {
            Level::Hold
        };
        (level, n)
    }
}

/// How often network maps are asked, in seconds. Scans run every 15 minutes.
const SLOW: i64 = 5 * 60;

/// One thing a machine reported as a problem, or as fine: a plugin value, a drive, a service.
#[derive(Debug, Clone, PartialEq)]
pub struct Fact {
    pub subject: String,
    pub message: String,
    pub level: Level,
}

/// Kinds of alerts whose facts are asked for less often than every check, with the seconds
/// between two questions.
pub const ASKED: [(Metric, i64); 3] = [
    (Metric::Plugin, SLOW),
    (Metric::Health, 15 * 60),
    (Metric::Service, 120),
];

/// The last answers per kind and machine, kept between checks.
#[derive(Default)]
pub struct Facts(HashMap<(Metric, String), (i64, Vec<Fact>)>);

impl Facts {
    /// Asks the machines that `wanted` names and whose last answer is old enough.
    pub async fn refresh(&mut self, state: &AppState, wanted: &[(Metric, &str)], t: i64) {
        self.0
            .retain(|(k, m), _| wanted.iter().any(|(kind, id)| kind == k && id == m));
        let due: Vec<(Metric, &str)> = wanted.iter().copied().filter(|(k, m)| self.due(*k, m, t)).collect();
        let answers = futures_util::future::join_all(due.iter().map(|(k, m)| facts(state, *k, m))).await;
        for ((k, m), a) in due.into_iter().zip(answers) {
            self.put(k, m, t, a);
        }
    }
    fn due(&self, kind: Metric, machine: &str, t: i64) -> bool {
        let every = ASKED.iter().find(|a| a.0 == kind).map_or(SLOW, |a| a.1);
        self.0
            .get(&(kind, machine.to_owned()))
            .is_none_or(|(at, _)| t - at >= every)
    }
    /// A machine without an answer keeps what it had: silence is not "solved".
    fn put(&mut self, kind: Metric, machine: &str, t: i64, answer: Option<Vec<Fact>>) {
        let slot = self.0.entry((kind, machine.to_owned())).or_default();
        slot.0 = t;
        if let Some(f) = answer {
            slot.1 = f;
        }
    }
    pub fn get(&self, kind: Metric, machine: &str) -> &[Fact] {
        self.0
            .get(&(kind, machine.to_owned()))
            .map_or(&[], |(_, f)| f.as_slice())
    }
}

async fn facts(state: &AppState, kind: Metric, id: &str) -> Option<Vec<Fact>> {
    match kind {
        Metric::Health => {
            let r: crate::health::Report = if id == LOCAL {
                state.health.report().await
            } else {
                ask(state, id, "storage/health").await?.json().await.ok()?
            };
            Some(r.items.iter().map(drive_fact).collect())
        }
        Metric::Service => {
            let all: Vec<Service> = if id == LOCAL {
                crate::services::read(state).await.ok()?
            } else {
                ask(state, id, "services").await?.json().await.ok()?
            };
            Some(all.into_iter().map(service_fact).collect())
        }
        _ => plugin_summary(state, id).await.map(|v| plugin_facts(&v)),
    }
}

fn drive_fact(i: &crate::health::Item) -> Fact {
    let subject = i.label();
    let level = match i.status {
        Status::Ok => Level::Clear,
        Status::Unknown => Level::Hold,
        Status::Warning | Status::Failing => Level::Breached,
    };
    let message = if level == Level::Clear {
        tr!("{subject} is healthy again", "{subject} ist wieder in Ordnung")
    } else {
        format!("{subject}: {}", i.why())
    };
    Fact {
        subject,
        message,
        level,
    }
}

fn service_fact(s: Service) -> Fact {
    let name = &s.name;
    let (level, message) = match s.active.as_str() {
        "failed" => (
            Level::Breached,
            tr!(
                "service {name} failed ({})",
                "Dienst {name} ist ausgefallen ({})",
                s.description
            ),
        ),
        // Between two tries of a crash loop: neither failed nor fine.
        "activating" | "deactivating" => (Level::Hold, String::new()),
        _ => (
            Level::Clear,
            tr!(
                "service {name} is no longer failed",
                "Dienst {name} ist nicht mehr ausgefallen"
            ),
        ),
    };
    Fact {
        subject: s.name,
        message,
        level,
    }
}

/// A label's text in the language of messages, in English, or whichever it has.
fn label_text(v: &Value) -> &str {
    v.as_str()
        .or_else(|| v[if crate::lang::german() { "de" } else { "en" }].as_str())
        .or_else(|| v["en"].as_str())
        .or_else(|| v.as_object()?.values().next()?.as_str())
        .unwrap_or_default()
}

/// Reads a machine's `/api/v1/plugins/summary`.
fn plugin_facts(summary: &Value) -> Vec<Fact> {
    let mut out = vec![];
    for c in summary.as_array().into_iter().flatten() {
        let name = c["name"].as_str().unwrap_or_default();
        for i in c["items"].as_array().into_iter().flatten() {
            let level = match (&i["alert"], &i["value"]) {
                (_, Value::Null) => Level::Hold,
                (Value::Bool(true), _) => Level::Breached,
                (Value::Bool(false), _) => Level::Clear,
                _ => continue,
            };
            let label = label_text(&i["label"]);
            let message = match (&i["message"], level) {
                (_, Level::Clear) => tr!("{name}: {label} is fine again", "{name}: {label} ist wieder in Ordnung"),
                (Value::Null, _) => format!("{name}: {label}"),
                (m, _) => format!("{name}: {}", label_text(m)),
            };
            out.push(Fact {
                subject: format!("{name}: {label}"),
                message,
                level,
            });
        }
    }
    out
}

/// `path` of a machine's agent API as JSON; None when it doesn't answer or is too old for it.
async fn ask(state: &AppState, id: &str, path: &str) -> Option<reqwest::Response> {
    let node = state.registry.get(id).await?;
    let res = state
        .http
        .get(format!("{}/api/v1/{path}", node.url))
        .bearer_auth(&node.token)
        .timeout(std::time::Duration::from_secs(25))
        .send()
        .await
        .ok()?;
    res.status().is_success().then_some(res)
}

pub async fn plugin_summary(state: &AppState, id: &str) -> Option<Value> {
    if id == LOCAL {
        return state.cfg.features.plugins.then_some(state.plugins.summary().await);
    }
    ask(state, id, "plugins/summary").await?.json().await.ok()
}

async fn network(state: &AppState, id: &str) -> Option<NetworkMap> {
    if id == LOCAL {
        return Some(state.discovery.map().await);
    }
    ask(state, id, "network").await?.json().await.ok()
}

/// Where each machine's network map was read up to.
#[derive(Default, Serialize, Deserialize)]
pub struct Newcomers {
    /// Machine id → its `last_scan` when it was last read.
    #[serde(default)]
    cursors: BTreeMap<String, u64>,
    /// Device id → when it was announced, so two machines on one network announce it once.
    #[serde(default)]
    announced: BTreeMap<String, u64>,
    #[serde(skip)]
    checked: i64,
    #[serde(skip)]
    path: PathBuf,
}

const REMEMBER: u64 = 7 * 24 * 3600;
/// Devices found this soon after a machine's first scan were there before it.
const SETTLE: u64 = 3600;
/// More at once is a network change, not a visitor.
const MAX_NEW: usize = 10;

pub struct NewDevice {
    pub machine: String,
    pub subject: String,
    pub message: String,
}

impl Newcomers {
    pub fn load(path: PathBuf) -> Self {
        let mut me: Self = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        me.path = path;
        me
    }

    /// No rule asks for new devices: forget, so a rule added later starts from that moment.
    pub fn forget(&mut self) {
        if !self.cursors.is_empty() {
            self.cursors.clear();
            self.announced.clear();
            let _ = std::fs::remove_file(&self.path);
        }
    }

    pub async fn check(&mut self, state: &AppState, machines: &[&str], t: i64) -> Vec<NewDevice> {
        if t - self.checked < SLOW {
            return vec![];
        }
        self.checked = t;
        let maps = futures_util::future::join_all(machines.iter().map(|id| network(state, id))).await;
        let maps: Vec<(&str, NetworkMap)> = machines
            .iter()
            .zip(maps)
            .filter_map(|(id, m)| Some((*id, m?)))
            .collect();
        let before = self.cursors.clone();
        let out = self.compare(&maps);
        if before != self.cursors
            && let Ok(bytes) = serde_json::to_vec(&self)
        {
            let path = self.path.clone();
            let _ = tokio::task::spawn_blocking(move || crate::setup::write_private(&path, &bytes)).await;
        }
        out
    }

    fn compare(&mut self, maps: &[(&str, NetworkMap)]) -> Vec<NewDevice> {
        let old = self.cursors.clone();
        let mut out = vec![];
        for (id, map) in maps {
            let Some(scan) = map.last_scan else { continue };
            self.announced.retain(|_, at| scan.saturating_sub(*at) < REMEMBER);
            let Some(cursor) = old.get(*id).copied() else {
                self.cursors.insert((*id).to_owned(), scan);
                continue;
            };
            if cursor == scan {
                continue;
            }
            self.cursors.insert((*id).to_owned(), scan);
            let began = map.devices.iter().map(|d| d.first_seen).min().unwrap_or(scan);
            let new = map.devices.iter().filter(|d| {
                !d.is_self
                    && d.first_seen > cursor
                    && d.first_seen > began + SETTLE
                    // Another machine has known it for longer.
                    && !maps.iter().any(|(m, other)| {
                        m != id && other.devices.iter().any(|o| o.id == d.id && o.first_seen <= cursor)
                    })
            });
            for d in new.take(MAX_NEW) {
                if self.announced.insert(d.id.clone(), scan).is_some() {
                    continue;
                }
                let subject = d
                    .name
                    .clone()
                    .or_else(|| d.hostname.clone())
                    .unwrap_or_else(|| d.ip.to_string());
                let mut message = tr!(
                    "{subject} joined the network at {}",
                    "{subject} ist neu im Netzwerk mit der Adresse {}",
                    d.ip
                );
                if let Some(v) = &d.vendor {
                    message.push_str(&tr!(", made by {v}", ", hergestellt von {v}"));
                }
                if let Some(m) = &d.mac {
                    message.push_str(&format!(" ({m})"));
                }
                if d.randomized_mac {
                    message.push_str(&tr!(
                        ". It uses a private address, so it can be a known phone or laptop.",
                        ". Es nutzt eine private Adresse, kann also ein bekanntes Handy oder ein bekannter Laptop sein."
                    ));
                }
                out.push(NewDevice {
                    machine: (*id).to_owned(),
                    subject,
                    message,
                });
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ctr(state: &str, status: &str) -> Ctr {
        serde_json::from_value(json!({ "name": "web", "state": state, "status": status })).unwrap()
    }

    #[test]
    fn a_loop_is_several_starts_and_ends_when_calm() {
        let mut r = Restarts::default();
        // One restart by hand is no loop.
        r.observe("pi", &[ctr("running", "Up 5 seconds")], 0);
        r.observe("pi", &[ctr("running", "Up 35 seconds")], 30);
        assert_eq!(r.level("pi", &ctr("running", "Up 35 seconds"), 30), (Level::Hold, 1));
        for t in [60, 90, 120] {
            r.observe("pi", &[ctr("restarting", "Restarting (1) 3 seconds ago")], t);
        }
        assert_eq!(r.level("pi", &ctr("restarting", ""), 120), (Level::Breached, 4));
        // Running for a moment between crashes doesn't end it.
        let up = ctr("running", "Up 2 minutes");
        r.observe("pi", std::slice::from_ref(&up), 240);
        assert_eq!(r.level("pi", &up, 240).0, Level::Breached);
        r.observe("pi", std::slice::from_ref(&up), 450);
        assert_eq!(r.level("pi", &up, 450).0, Level::Clear);
        r.observe("pi", std::slice::from_ref(&up), 5000);
        assert!(r.0.is_empty());
    }

    fn map(scan: u64, devices: &[(&str, u64)]) -> NetworkMap {
        let devices: Vec<Value> = devices
            .iter()
            .map(|(id, seen)| {
                json!({ "id": id, "ip": "192.168.1.9", "mac": id, "vendor": "Acme", "name": null, "hostname": null,
                        "kind": "unknown", "model": null, "description": null, "rtt_ms": null, "online": true,
                        "first_seen": seen, "last_seen": scan })
            })
            .collect();
        serde_json::from_value(
            json!({ "last_scan": scan, "duration_ms": null, "error": null, "gateway": null, "devices": devices }),
        )
        .unwrap()
    }

    #[test]
    fn new_devices_are_announced_once() {
        let mut n = Newcomers::default();
        let known = [("a", 100), ("b", 9000)];
        // The first look only sets the starting point.
        assert!(n.compare(&[("pi", map(10_000, &known))]).is_empty());
        let next = [("a", 100), ("b", 9000), ("c", 11_000)];
        let out = n.compare(&[("pi", map(11_000, &next)), ("nas", map(11_000, &next))]);
        assert_eq!(out.len(), 1);
        assert!(out[0].message.contains("192.168.1.9, made by Acme (c)"));
        // The other machine finds it later: said already.
        assert!(
            n.compare(&[("nas", map(12_000, &[("a", 100), ("c", 12_000)]))])
                .is_empty()
        );
        // A machine that knew it for longer.
        let late = [("a", 100), ("b", 13_000)];
        assert!(
            n.compare(&[("nas", map(13_000, &late)), ("pi", map(13_000, &next))])
                .is_empty()
        );
    }

    #[test]
    fn plugin_answers_become_facts() {
        let v = json!([{ "name": "Jellyfin", "items": [
            { "label": { "en": "Restart needed" }, "value": true, "alert": true, "message": { "en": "needs a restart" } },
            { "label": "Update", "value": false, "alert": false, "message": null },
            { "label": "Down", "value": null, "alert": false, "message": null },
            { "label": "Streams", "value": 2, "alert": null, "message": null }
        ]}]);
        let mut p = Facts::default();
        let kind = Metric::Plugin;
        assert!(p.due(kind, "pi", 0));
        p.put(kind, "pi", 0, Some(plugin_facts(&v)));
        assert!(!p.due(kind, "pi", 60));
        assert!(p.due(kind, "pi", 300) && p.due(Metric::Health, "pi", 0));
        let levels: Vec<_> = p.get(kind, "pi").iter().map(|f| f.level).collect();
        assert_eq!(levels, [Level::Breached, Level::Clear, Level::Hold]);
        assert_eq!(p.get(kind, "pi")[0].message, "Jellyfin: needs a restart");
        p.put(kind, "pi", 400, None);
        assert_eq!(p.get(kind, "pi").len(), 3);
    }

    #[test]
    fn drives_and_services_become_facts() {
        let mut i = crate::health::Item {
            kind: "drive".into(),
            id: "sda".into(),
            status: Status::Warning,
            reasons: vec![crate::health::Reason {
                code: "pending".into(),
                n: 8,
            }],
            ..Default::default()
        };
        let f = drive_fact(&i);
        assert_eq!(
            (f.level, f.message.as_str()),
            (Level::Breached, "drive sda: 8 unreadable sectors")
        );
        crate::lang::set("de");
        assert_eq!(drive_fact(&i).message, "Laufwerk sda: 8 nicht lesbare Sektoren");
        i.status = Status::Unknown;
        assert_eq!(drive_fact(&i).level, Level::Hold);
        let s = |active: &str| Service {
            name: "nginx".into(),
            active: active.into(),
            sub: String::new(),
            description: "Web".into(),
        };
        let levels: Vec<_> = ["failed", "activating", "active", "inactive"]
            .iter()
            .map(|a| service_fact(s(a)).level)
            .collect();
        assert_eq!(levels, [Level::Breached, Level::Hold, Level::Clear, Level::Clear]);
    }
}
