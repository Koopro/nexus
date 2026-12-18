//! Device alerts: rules for high CPU, memory, full disks, temperature, machines going offline and
//! containers that stop or turn unhealthy. The hub checks every machine every [`INTERVAL`] and
//! sends alerts through the notification channels set up for uptime monitors.
//!
//! Rules live in `data_dir/alerts.json`; fired and resolved alerts are appended to
//! `data_dir/alerts-events.jsonl` (the last [`MAX_EVENTS`] are kept).

use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    time::Duration,
};

use axum::{
    Json, Router,
    extract::{Path as UrlPath, State},
    routing::{get, put},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::{io::AsyncWriteExt, sync::RwLock};

use crate::{
    AppState,
    error::{AppError, AppResult},
    monitor::{
        human_duration,
        notify::{Alert, Event},
        now,
    },
    nodes::LOCAL,
};

pub const INTERVAL: Duration = Duration::from_secs(30);
const MAX_EVENTS: usize = 300;
/// A value has to drop this far below the limit before an alert counts as resolved, so a value
/// hovering around the limit doesn't send a message every half minute.
const HYSTERESIS: f64 = 5.0;
/// Disks smaller than this are skipped unless a rule names them.
const MIN_DISK: u64 = 1 << 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Metric {
    Cpu,
    Memory,
    Disk,
    Temperature,
    Offline,
    Container,
}

impl Metric {
    fn has_threshold(self) -> bool {
        matches!(self, Metric::Cpu | Metric::Memory | Metric::Disk | Metric::Temperature)
    }
    fn unit(self) -> &'static str {
        if self == Metric::Temperature { "°C" } else { "%" }
    }
}

fn yes() -> bool {
    true
}
fn default_for() -> u64 {
    300
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Rule {
    #[serde(default)]
    pub id: String,
    pub metric: Metric,
    /// Percent for CPU, memory and disk; °C for temperature; unused otherwise.
    #[serde(default)]
    pub threshold: f64,
    /// How long the problem has to last before an alert goes out.
    #[serde(default = "default_for")]
    pub for_secs: u64,
    /// Machine ids; empty means every machine.
    #[serde(default)]
    pub machines: Vec<String>,
    /// Disk mount point, sensor name or container name (`*` matches anything); empty means all.
    #[serde(default)]
    pub filter: String,
    /// Notification channel ids (shared with uptime monitors).
    #[serde(default)]
    pub notifiers: Vec<String>,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Send the alert again every this many minutes while it lasts; 0 sends it once.
    #[serde(default)]
    pub repeat_mins: u64,
}

impl Rule {
    fn validate(&mut self) -> Result<(), String> {
        let (lo, hi) = match self.metric {
            Metric::Cpu | Metric::Memory | Metric::Disk => (1.0, 100.0),
            Metric::Temperature => (20.0, 150.0),
            _ => (0.0, 0.0),
        };
        if self.metric.has_threshold() && !(lo..=hi).contains(&self.threshold) {
            return Err(format!("limit must be between {lo} and {hi}"));
        }
        if !self.metric.has_threshold() {
            self.threshold = 0.0;
        }
        if self.for_secs > 86_400 {
            return Err("wait at most a day before alerting".into());
        }
        if self.repeat_mins > 10_080 {
            return Err("repeat at most once a week".into());
        }
        self.filter = self.filter.trim().into();
        if self.filter.chars().count() > 200 {
            return Err("filter is too long".into());
        }
        self.machines.retain(|m| !m.trim().is_empty());
        self.machines.dedup();
        self.notifiers.dedup();
        Ok(())
    }

    fn applies_to(&self, machine: &str) -> bool {
        self.machines.is_empty() || self.machines.iter().any(|m| m == machine)
    }
}

/// Rules a new hub starts with. They show up in the panel right away; messages go out once a
/// channel is picked.
fn default_rules(notifiers: Vec<String>) -> Vec<Rule> {
    let rule = |metric, threshold, for_secs| Rule {
        id: new_id(),
        metric,
        threshold,
        for_secs,
        machines: Vec::new(),
        filter: String::new(),
        notifiers: notifiers.clone(),
        enabled: true,
        repeat_mins: 0,
    };
    vec![
        rule(Metric::Cpu, 90.0, 300),
        rule(Metric::Memory, 90.0, 300),
        rule(Metric::Disk, 90.0, 0),
        rule(Metric::Temperature, 80.0, 120),
        rule(Metric::Offline, 0.0, 120),
        rule(Metric::Container, 0.0, 60),
    ]
}

fn new_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..12].to_string()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Store {
    #[serde(default)]
    pub rules: Vec<Rule>,
}

/// One alert that fired or resolved.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AlertEvent {
    pub time: i64,
    pub rule: String,
    pub metric: Metric,
    pub machine: String,
    pub machine_name: String,
    pub subject: String,
    pub firing: bool,
    pub message: String,
}

/// A problem being watched: either waiting out `for_secs` or already alerted.
#[derive(Debug, Clone)]
struct Track {
    since: i64,
    firing: bool,
    value: f64,
    message: String,
    machine_name: String,
    last_sent: i64,
}

/// Key of a track: rule, machine, subject (mount, sensor or container).
type Key = (String, String, String);

pub struct Alerts {
    path: PathBuf,
    events_path: PathBuf,
    fresh: bool,
    pub store: RwLock<Store>,
    tracks: RwLock<HashMap<Key, Track>>,
    pub events: RwLock<VecDeque<AlertEvent>>,
    /// Containers seen running, per machine. Only those alert when they stop, so containers
    /// that were never meant to run (one-off jobs) stay quiet.
    seen_running: RwLock<HashSet<(String, String)>>,
    /// Machines this hub reached at least once; offline alerts only for those.
    seen_online: RwLock<HashSet<String>>,
}

impl Alerts {
    pub fn load(data_dir: &Path) -> anyhow::Result<Self> {
        let path = data_dir.join("alerts.json");
        let events_path = data_dir.join("alerts-events.jsonl");
        let (store, fresh) = match std::fs::read_to_string(&path) {
            Ok(s) => (serde_json::from_str(&s)?, false),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Store::default(), true),
            Err(e) => return Err(e.into()),
        };
        let mut events: VecDeque<AlertEvent> = std::fs::read_to_string(&events_path)
            .unwrap_or_default()
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect();
        while events.len() > MAX_EVENTS {
            events.pop_front();
        }
        Ok(Self {
            path,
            events_path,
            fresh,
            store: RwLock::new(store),
            tracks: RwLock::default(),
            events: RwLock::new(events),
            seen_running: RwLock::default(),
            seen_online: RwLock::default(),
        })
    }

    /// Starts the check loop. Called once on the hub.
    pub async fn start(&self, state: &AppState) {
        if self.fresh {
            let notifiers = state
                .monitoring
                .store
                .read()
                .await
                .notifiers
                .iter()
                .filter(|n| n.default_on)
                .map(|n| n.id.clone())
                .collect();
            let store = Store {
                rules: default_rules(notifiers),
            };
            if let Err(e) = self.save(&store).await {
                tracing::warn!("could not save default alert rules: {e}");
            }
            *self.store.write().await = store;
        }
        let st = state.clone();
        tokio::spawn(async move {
            // Give machines a moment after a restart before judging them.
            tokio::time::sleep(Duration::from_secs(20)).await;
            let mut tick = tokio::time::interval(INTERVAL);
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tick.tick().await;
                st.alerts.check(&st).await;
            }
        });
    }

    pub async fn save(&self, store: &Store) -> anyhow::Result<()> {
        if let Some(dir) = self.path.parent() {
            tokio::fs::create_dir_all(dir).await?;
        }
        let tmp = self.path.with_extension("json.tmp");
        tokio::fs::write(&tmp, serde_json::to_vec_pretty(store)?).await?;
        tokio::fs::rename(&tmp, &self.path).await?;
        Ok(())
    }

    /// Forgets what a rule was watching, after it changed or was deleted.
    async fn reset_rule(&self, id: &str) {
        self.tracks.write().await.retain(|k, _| k.0 != id);
    }

    async fn check(&self, state: &AppState) {
        let rules: Vec<Rule> = self
            .store
            .read()
            .await
            .rules
            .iter()
            .filter(|r| r.enabled)
            .cloned()
            .collect();
        if rules.is_empty() {
            self.tracks.write().await.clear();
            return;
        }
        let machines = machines(state).await;
        let want_containers: HashSet<&str> = machines
            .iter()
            .filter(|(id, _)| rules.iter().any(|r| r.metric == Metric::Container && r.applies_to(id)))
            .map(|(id, _)| id.as_str())
            .collect();
        let observed = futures_util::future::join_all(
            machines
                .iter()
                .map(|(id, _)| observe(state, id, want_containers.contains(id.as_str()))),
        )
        .await;

        let t = now();
        let mut findings: Vec<Finding> = Vec::new();
        let mut unreachable: HashSet<&str> = HashSet::new();
        {
            let mut online = self.seen_online.write().await;
            let mut running = self.seen_running.write().await;
            for ((id, name), obs) in machines.iter().zip(&observed) {
                match obs {
                    Some(o) => {
                        online.insert(id.clone());
                        for r in rules.iter().filter(|r| r.applies_to(id)) {
                            evaluate(r, id, name, o, &running, &mut findings);
                        }
                        if let Some(cs) = &o.containers {
                            // A stopped container stays "seen running" until it is removed, so
                            // its alert lasts until it runs again.
                            let names: HashSet<&str> = cs.iter().map(|c| c.name.as_str()).collect();
                            running.retain(|(m, n)| m != id || names.contains(n.as_str()));
                            for c in cs.iter().filter(|c| c.state == "running") {
                                running.insert((id.clone(), c.name.clone()));
                            }
                        }
                    }
                    None => {
                        unreachable.insert(id);
                        if online.contains(id) {
                            for r in rules.iter().filter(|r| r.metric == Metric::Offline && r.applies_to(id)) {
                                findings.push(Finding {
                                    rule: r.clone(),
                                    machine: id.clone(),
                                    machine_name: name.clone(),
                                    subject: String::new(),
                                    value: 0.0,
                                    level: Level::Breached,
                                    message: format!("{name} does not answer"),
                                });
                            }
                        }
                    }
                }
            }
        }

        let names: HashMap<&str, &str> = machines.iter().map(|(i, n)| (i.as_str(), n.as_str())).collect();
        let mut out: Vec<(Rule, AlertEvent)> = Vec::new();
        {
            let mut tracks = self.tracks.write().await;
            let mut seen: HashSet<Key> = HashSet::new();
            for f in findings {
                let key = (f.rule.id.clone(), f.machine.clone(), f.subject.clone());
                seen.insert(key.clone());
                match f.level {
                    Level::Breached => {
                        let tr = tracks.entry(key).or_insert_with(|| Track {
                            since: t,
                            firing: false,
                            value: f.value,
                            message: f.message.clone(),
                            machine_name: f.machine_name.clone(),
                            last_sent: 0,
                        });
                        tr.value = f.value;
                        tr.message = f.message.clone();
                        let due = if tr.firing {
                            f.rule.repeat_mins > 0 && t - tr.last_sent >= (f.rule.repeat_mins * 60) as i64
                        } else {
                            t - tr.since >= f.rule.for_secs as i64
                        };
                        if due {
                            let message = if t - tr.since >= 60 {
                                format!("{} (for {})", f.message, human_duration(t - tr.since))
                            } else {
                                f.message.clone()
                            };
                            tr.firing = true;
                            tr.last_sent = t;
                            out.push((f.rule.clone(), event(&f, true, message, t)));
                        }
                    }
                    Level::Hold => {}
                    Level::Clear => {
                        if let Some(tr) = tracks.remove(&key)
                            && tr.firing
                        {
                            let message = format!("{} (was a problem for {})", f.message, human_duration(t - tr.since));
                            out.push((f.rule.clone(), event(&f, false, message, t)));
                        }
                    }
                }
            }
            // Problems that went away without a reading saying so: a disk unmounted, a container
            // removed, a machine removed. Unreachable machines keep what they had.
            let rule_ids: HashMap<&str, &Rule> = rules.iter().map(|r| (r.id.as_str(), r)).collect();
            let gone: Vec<Key> = tracks
                .keys()
                .filter(|k| !seen.contains(*k) && !unreachable.contains(k.1.as_str()))
                .cloned()
                .collect();
            for key in gone {
                let Some(tr) = tracks.remove(&key) else { continue };
                let (Some(rule), true) = (rule_ids.get(key.0.as_str()), tr.firing) else {
                    continue;
                };
                if !names.contains_key(key.1.as_str()) {
                    continue;
                }
                let f = Finding {
                    rule: (*rule).clone(),
                    machine: key.1.clone(),
                    machine_name: tr.machine_name.clone(),
                    subject: key.2.clone(),
                    value: tr.value,
                    level: Level::Clear,
                    message: format!("{} is gone", subject_label(rule.metric, &key.2)),
                };
                out.push(((*rule).clone(), event(&f, false, f.message.clone(), t)));
            }
        }

        if out.is_empty() {
            return;
        }
        let all_notifiers = state.monitoring.store.read().await.notifiers.clone();
        let mut lines = String::new();
        {
            let mut events = self.events.write().await;
            for (rule, ev) in &out {
                if ev.firing {
                    tracing::warn!(machine = %ev.machine_name, "alert: {}", ev.message);
                } else {
                    tracing::info!(machine = %ev.machine_name, "resolved: {}", ev.message);
                }
                lines.push_str(&serde_json::to_string(ev).unwrap_or_default());
                lines.push('\n');
                events.push_back(ev.clone());
                let notifiers: Vec<_> = all_notifiers
                    .iter()
                    .filter(|n| rule.notifiers.contains(&n.id))
                    .cloned()
                    .collect();
                if !notifiers.is_empty() {
                    state.monitoring.notify(state, &notifiers, to_alert(ev));
                }
            }
            let overflow = events.len() > MAX_EVENTS + 50;
            while events.len() > MAX_EVENTS {
                events.pop_front();
            }
            if overflow {
                // Rewrite the file now and then so it doesn't grow forever.
                lines = events
                    .iter()
                    .filter_map(|e| serde_json::to_string(e).ok())
                    .map(|l| l + "\n")
                    .collect();
                let _ = tokio::fs::write(&self.events_path, &lines).await;
                return;
            }
        }
        if let Err(e) = append(&self.events_path, &lines).await {
            tracing::warn!("could not write alert history: {e}");
        }
    }

    /// Alerts that are firing right now, newest first.
    async fn active(&self) -> Vec<Value> {
        let rules = self.store.read().await.rules.clone();
        let mut list: Vec<(i64, Value)> = self
            .tracks
            .read()
            .await
            .iter()
            .filter(|(_, tr)| tr.firing)
            .filter_map(|((rule, machine, subject), tr)| {
                let r = rules.iter().find(|r| &r.id == rule)?;
                Some((
                    tr.since,
                    json!({
                        "rule": rule,
                        "metric": r.metric,
                        "machine": machine,
                        "machine_name": tr.machine_name,
                        "subject": subject,
                        "value": tr.value,
                        "since": tr.since,
                        "message": tr.message,
                    }),
                ))
            })
            .collect();
        list.sort_by_key(|(t, _)| std::cmp::Reverse(*t));
        list.into_iter().map(|(_, v)| v).collect()
    }
}

async fn append(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        tokio::fs::create_dir_all(dir).await?;
    }
    let mut f = tokio::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .await?;
    f.write_all(text.as_bytes()).await
}

fn event(f: &Finding, firing: bool, message: String, t: i64) -> AlertEvent {
    AlertEvent {
        time: t,
        rule: f.rule.id.clone(),
        metric: f.rule.metric,
        machine: f.machine.clone(),
        machine_name: f.machine_name.clone(),
        subject: f.subject.clone(),
        firing,
        message,
    }
}

fn to_alert(ev: &AlertEvent) -> Alert {
    let what = headline(ev.metric, &ev.subject, ev.firing);
    Alert {
        event: if ev.firing {
            Event::DeviceAlert
        } else {
            Event::DeviceResolved
        },
        monitor_id: ev.rule.clone(),
        monitor: format!("{}: {what}", ev.machine_name),
        kind: "device",
        target: ev.machine_name.clone(),
        message: ev.message.clone(),
        time: ev.time,
    }
}

fn subject_label(metric: Metric, subject: &str) -> String {
    match metric {
        Metric::Disk => format!("disk {subject}"),
        Metric::Container => format!("container {subject}"),
        Metric::Temperature if !subject.is_empty() => format!("sensor {subject}"),
        _ => "the machine".into(),
    }
}

/// Short text for notification titles.
fn headline(metric: Metric, subject: &str, firing: bool) -> String {
    match (metric, firing) {
        (Metric::Cpu, true) => "high CPU load".into(),
        (Metric::Memory, true) => "memory almost full".into(),
        (Metric::Disk, true) => format!("disk {subject} almost full"),
        (Metric::Temperature, true) => "running hot".into(),
        (Metric::Offline, true) => "offline".into(),
        (Metric::Container, true) => format!("container {subject} has a problem"),
        (Metric::Cpu, false) => "CPU load back to normal".into(),
        (Metric::Memory, false) => "memory back to normal".into(),
        (Metric::Disk, false) => format!("disk {subject} back to normal"),
        (Metric::Temperature, false) => "temperature back to normal".into(),
        (Metric::Offline, false) => "back online".into(),
        (Metric::Container, false) => format!("container {subject} is fine again"),
    }
}

// ---------------------------------------------------------------------------------------------
// Reading machines

#[derive(Debug, Default, Deserialize)]
struct Sys {
    #[serde(default)]
    cpu: SysCpu,
    #[serde(default)]
    memory: SysMemory,
    #[serde(default)]
    disks: Vec<SysDisk>,
    #[serde(default)]
    temperatures: Vec<SysTemp>,
}
#[derive(Debug, Default, Deserialize)]
struct SysCpu {
    #[serde(default)]
    usage: f64,
}
#[derive(Debug, Default, Deserialize)]
struct SysMemory {
    #[serde(default)]
    total: u64,
    #[serde(default)]
    available: u64,
}
#[derive(Debug, Deserialize)]
struct SysDisk {
    mount: String,
    total: u64,
    available: u64,
}
#[derive(Debug, Deserialize)]
struct SysTemp {
    label: String,
    celsius: f64,
}
#[derive(Debug, Deserialize)]
struct Ctr {
    name: String,
    state: String,
    #[serde(default)]
    status: String,
}

#[derive(Debug, Default)]
struct Observation {
    sys: Option<Sys>,
    containers: Option<Vec<Ctr>>,
}

/// Every machine the hub knows: (id, name), this one first.
async fn machines(state: &AppState) -> Vec<(String, String)> {
    let mut out = vec![(LOCAL.to_string(), state.cfg.display_name())];
    out.extend(state.registry.all().await.into_iter().map(|n| (n.id, n.name)));
    out
}

/// Reads a machine's metrics (and containers when asked). None when it can't be reached.
async fn observe(state: &AppState, id: &str, containers: bool) -> Option<Observation> {
    if id == LOCAL {
        let bytes = state.metrics.read().await.latest_json.clone();
        let sys = serde_json::from_slice(&bytes).ok();
        let containers = match (containers, &state.docker) {
            (true, Some(d)) => crate::docker::list_rows(d)
                .await
                .ok()
                .and_then(|rows| serde_json::to_value(rows).ok())
                .and_then(|v| serde_json::from_value(v).ok()),
            _ => None,
        };
        return Some(Observation { sys, containers });
    }
    let node = state.registry.get(id).await?;
    let get = |path: &str| {
        state
            .http
            .get(format!("{}/api/v1/{path}", node.url))
            .bearer_auth(&node.token)
            .timeout(Duration::from_secs(10))
            .send()
    };
    let res = get("system").await.ok()?;
    if !res.status().is_success() {
        return None;
    }
    let sys = res.json::<Sys>().await.ok();
    let containers = if containers {
        match get("containers").await {
            Ok(r) if r.status().is_success() => r.json::<Vec<Ctr>>().await.ok(),
            _ => None,
        }
    } else {
        None
    };
    Some(Observation { sys, containers })
}

// ---------------------------------------------------------------------------------------------
// Judging readings

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Level {
    Breached,
    /// Below the limit but not by enough to call it resolved.
    Hold,
    Clear,
}

#[derive(Debug)]
struct Finding {
    rule: Rule,
    machine: String,
    machine_name: String,
    subject: String,
    value: f64,
    level: Level,
    message: String,
}

fn level(value: f64, limit: f64) -> Level {
    if value >= limit {
        Level::Breached
    } else if value > limit - HYSTERESIS {
        Level::Hold
    } else {
        Level::Clear
    }
}

/// `*` matches any run of characters; without one the whole name has to match. Case-insensitive.
pub fn glob(pattern: &str, name: &str) -> bool {
    let (p, n) = (pattern.to_lowercase(), name.to_lowercase());
    let parts: Vec<&str> = p.split('*').collect();
    if parts.len() == 1 {
        return p == n;
    }
    let mut rest = n.as_str();
    for (i, part) in parts.iter().enumerate() {
        if part.is_empty() {
            continue;
        }
        if i == 0 {
            let Some(r) = rest.strip_prefix(part) else { return false };
            rest = r;
        } else if i == parts.len() - 1 {
            return rest.ends_with(part);
        } else {
            let Some(pos) = rest.find(part) else { return false };
            rest = &rest[pos + part.len()..];
        }
    }
    true
}

fn matches_filter(filter: &str, name: &str) -> bool {
    filter.is_empty() || filter.split(',').map(str::trim).any(|f| !f.is_empty() && glob(f, name))
}

fn evaluate(
    r: &Rule,
    machine: &str,
    name: &str,
    o: &Observation,
    running: &HashSet<(String, String)>,
    out: &mut Vec<Finding>,
) {
    let mut push = |subject: String, value: f64, level: Level, message: String| {
        out.push(Finding {
            rule: r.clone(),
            machine: machine.into(),
            machine_name: name.into(),
            subject,
            value,
            level,
            message,
        })
    };
    let limit = r.threshold;
    let unit = r.metric.unit();
    match r.metric {
        Metric::Offline => push(String::new(), 0.0, Level::Clear, format!("{name} answers again")),
        Metric::Cpu => {
            let Some(s) = &o.sys else { return };
            let v = s.cpu.usage;
            push(
                String::new(),
                v,
                level(v, limit),
                format!("CPU at {v:.0}% (limit {limit:.0}%)"),
            );
        }
        Metric::Memory => {
            let Some(s) = &o.sys else { return };
            if s.memory.total == 0 {
                return;
            }
            let v = (s.memory.total.saturating_sub(s.memory.available)) as f64 / s.memory.total as f64 * 100.0;
            push(
                String::new(),
                v,
                level(v, limit),
                format!("memory {v:.0}% used (limit {limit:.0}%)"),
            );
        }
        Metric::Disk => {
            let Some(s) = &o.sys else { return };
            // Tiny mounts (boot partitions, read-only images) are often full by design; they're
            // only watched when the filter names them.
            let watched = |d: &&SysDisk| {
                d.total > 0 && matches_filter(&r.filter, &d.mount) && (!r.filter.is_empty() || d.total >= MIN_DISK)
            };
            for d in s.disks.iter().filter(watched) {
                let v = (d.total.saturating_sub(d.available)) as f64 / d.total as f64 * 100.0;
                let free = bytes(d.available);
                push(
                    d.mount.clone(),
                    v,
                    level(v, limit),
                    format!("disk {} {v:.0}% full, {free} free (limit {limit:.0}%)", d.mount),
                );
            }
        }
        Metric::Temperature => {
            let Some(s) = &o.sys else { return };
            let hottest = s
                .temperatures
                .iter()
                .filter(|t| t.celsius.is_finite() && t.celsius > 0.0 && matches_filter(&r.filter, &t.label))
                .max_by(|a, b| a.celsius.total_cmp(&b.celsius));
            if let Some(t) = hottest {
                let v = t.celsius;
                push(
                    String::new(),
                    v,
                    level(v, limit),
                    format!("{} at {v:.0}{unit} (limit {limit:.0}{unit})", t.label),
                );
            }
        }
        Metric::Container => {
            let Some(cs) = &o.containers else { return };
            for c in cs.iter().filter(|c| matches_filter(&r.filter, &c.name)) {
                let unhealthy = c.state == "running" && c.status.contains("(unhealthy)");
                let stopped = c.state != "running" && running.contains(&(machine.to_string(), c.name.clone()));
                let (level, message) = if unhealthy {
                    (Level::Breached, format!("container {} is unhealthy", c.name))
                } else if stopped {
                    let st = if c.status.is_empty() {
                        c.state.clone()
                    } else {
                        c.status.clone()
                    };
                    (Level::Breached, format!("container {} stopped ({st})", c.name))
                } else if c.state == "running" {
                    (Level::Clear, format!("container {} is running and healthy", c.name))
                } else {
                    // Stopped and never seen running: not watched. Ends an alert from before
                    // the hub restarted only when the container runs again.
                    (Level::Hold, String::new())
                };
                push(c.name.clone(), 0.0, level, message);
            }
        }
    }
}

pub fn bytes(n: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = n as f64;
    let mut i = 0;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{n} B")
    } else {
        format!("{v:.1} {}", UNITS[i])
    }
}

// ---------------------------------------------------------------------------------------------
// API (hub only, needs a panel session)

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/alerts", get(overview))
        .route("/api/alerts/rules", axum::routing::post(create))
        .route("/api/alerts/rules/{id}", put(update).delete(remove))
}

async fn overview(State(state): State<AppState>) -> Json<Value> {
    let rules = state.alerts.store.read().await.rules.clone();
    let events: Vec<AlertEvent> = state
        .alerts
        .events
        .read()
        .await
        .iter()
        .rev()
        .take(100)
        .cloned()
        .collect();
    Json(json!({
        "rules": rules,
        "active": state.alerts.active().await,
        "events": events,
        "interval": INTERVAL.as_secs(),
    }))
}

async fn create(State(state): State<AppState>, Json(mut rule): Json<Rule>) -> AppResult<Json<Rule>> {
    rule.validate().map_err(AppError::bad_request)?;
    rule.id = new_id();
    let mut store = state.alerts.store.write().await;
    if store.rules.len() >= 200 {
        return Err(AppError::bad_request("too many rules"));
    }
    let mut next = store.clone();
    next.rules.push(rule.clone());
    state.alerts.save(&next).await?;
    *store = next;
    Ok(Json(rule))
}

async fn update(
    State(state): State<AppState>,
    UrlPath(id): UrlPath<String>,
    Json(mut rule): Json<Rule>,
) -> AppResult<Json<Rule>> {
    rule.validate().map_err(AppError::bad_request)?;
    rule.id = id.clone();
    let mut store = state.alerts.store.write().await;
    let mut next = store.clone();
    let slot = next
        .rules
        .iter_mut()
        .find(|r| r.id == id)
        .ok_or_else(|| AppError::not_found("no such rule"))?;
    *slot = rule.clone();
    state.alerts.save(&next).await?;
    *store = next;
    drop(store);
    state.alerts.reset_rule(&id).await;
    Ok(Json(rule))
}

async fn remove(State(state): State<AppState>, UrlPath(id): UrlPath<String>) -> AppResult<Json<Value>> {
    let mut store = state.alerts.store.write().await;
    let mut next = store.clone();
    let before = next.rules.len();
    next.rules.retain(|r| r.id != id);
    if next.rules.len() == before {
        return Err(AppError::not_found("no such rule"));
    }
    state.alerts.save(&next).await?;
    *store = next;
    drop(store);
    state.alerts.reset_rule(&id).await;
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(metric: Metric, threshold: f64) -> Rule {
        Rule {
            id: "r".into(),
            metric,
            threshold,
            for_secs: 0,
            machines: Vec::new(),
            filter: String::new(),
            notifiers: Vec::new(),
            enabled: true,
            repeat_mins: 0,
        }
    }

    fn sys(cpu: f64, temps: &[(&str, f64)], disks: &[(&str, u64, u64)]) -> Observation {
        Observation {
            sys: Some(Sys {
                cpu: SysCpu { usage: cpu },
                memory: SysMemory {
                    total: 100,
                    available: 50,
                },
                disks: disks
                    .iter()
                    .map(|&(m, total, available)| SysDisk {
                        mount: m.into(),
                        total,
                        available,
                    })
                    .collect(),
                temperatures: temps
                    .iter()
                    .map(|&(l, c)| SysTemp {
                        label: l.into(),
                        celsius: c,
                    })
                    .collect(),
            }),
            containers: None,
        }
    }

    fn eval(r: &Rule, o: &Observation, running: &HashSet<(String, String)>) -> Vec<Finding> {
        let mut out = Vec::new();
        evaluate(r, "pi", "Pi", o, running, &mut out);
        out
    }

    #[test]
    fn thresholds_have_hysteresis() {
        assert_eq!(level(95.0, 90.0), Level::Breached);
        assert_eq!(level(90.0, 90.0), Level::Breached);
        assert_eq!(level(87.0, 90.0), Level::Hold);
        assert_eq!(level(80.0, 90.0), Level::Clear);
    }

    #[test]
    fn cpu_disk_and_temperature() {
        let o = sys(
            97.0,
            &[("cpu_thermal", 82.0), ("nvme", 45.0)],
            &[
                ("/", 100 << 30, 5 << 30),
                ("/data", 100 << 30, 60 << 30),
                ("/boot", 1 << 20, 1 << 10),
            ],
        );
        let f = eval(&rule(Metric::Cpu, 90.0), &o, &HashSet::new());
        assert_eq!(f[0].level, Level::Breached);

        let f = eval(&rule(Metric::Disk, 90.0), &o, &HashSet::new());
        assert_eq!(f.len(), 2);
        assert_eq!((f[0].subject.as_str(), f[0].level), ("/", Level::Breached));
        assert_eq!(f[1].level, Level::Clear);

        let mut boot = rule(Metric::Disk, 90.0);
        boot.filter = "/boot".into();
        assert_eq!(eval(&boot, &o, &HashSet::new())[0].level, Level::Breached);

        let mut only_data = rule(Metric::Disk, 90.0);
        only_data.filter = "/data".into();
        assert_eq!(eval(&only_data, &o, &HashSet::new()).len(), 1);

        let f = eval(&rule(Metric::Temperature, 80.0), &o, &HashSet::new());
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].level, Level::Breached);
        assert!(f[0].message.contains("cpu_thermal"));

        let f = eval(&rule(Metric::Memory, 90.0), &o, &HashSet::new());
        assert_eq!(f[0].level, Level::Clear);
    }

    #[test]
    fn containers_alert_only_after_running() {
        let o = Observation {
            sys: None,
            containers: Some(vec![
                Ctr {
                    name: "web".into(),
                    state: "exited".into(),
                    status: "Exited (1) 2 minutes ago".into(),
                },
                Ctr {
                    name: "job".into(),
                    state: "exited".into(),
                    status: "Exited (0)".into(),
                },
                Ctr {
                    name: "db".into(),
                    state: "running".into(),
                    status: "Up 2 hours (unhealthy)".into(),
                },
            ]),
        };
        let running: HashSet<_> = [("pi".to_string(), "web".to_string())].into();
        let f = eval(&rule(Metric::Container, 0.0), &o, &running);
        let by = |n: &str| f.iter().find(|x| x.subject == n).unwrap().level;
        assert_eq!(by("web"), Level::Breached);
        assert_eq!(by("job"), Level::Hold);
        assert_eq!(by("db"), Level::Breached);

        let mut only = rule(Metric::Container, 0.0);
        only.filter = "we*".into();
        assert_eq!(eval(&only, &o, &running).len(), 1);
    }

    #[test]
    fn globs() {
        assert!(glob("web", "WEB"));
        assert!(!glob("web", "web-1"));
        assert!(glob("web*", "web-1"));
        assert!(glob("*-db", "app-db"));
        assert!(glob("a*b*c", "aXXbYYc"));
        assert!(!glob("a*b*c", "aXXbYY"));
        assert!(glob("*", "anything"));
        assert!(matches_filter("", "x"));
        assert!(matches_filter("nginx, *-db", "app-db"));
    }

    #[test]
    fn validation() {
        let mut r = rule(Metric::Cpu, 0.0);
        assert!(r.validate().is_err());
        r.threshold = 85.0;
        assert!(r.validate().is_ok());
        let mut o = rule(Metric::Offline, 50.0);
        assert!(o.validate().is_ok());
        assert_eq!(o.threshold, 0.0);
    }

    #[test]
    fn defaults_cover_every_kind() {
        let rules = default_rules(vec!["n1".into()]);
        assert_eq!(rules.len(), 6);
        for mut r in rules {
            assert!(r.validate().is_ok(), "{:?}", r.metric);
        }
    }
}
