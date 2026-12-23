//! Uptime monitoring on the hub: HTTP, keyword, TCP, ping, DNS and container checks, with
//! history, response times, alerts, maintenance windows and public status pages.
//!
//! Configuration is kept in `data_dir/monitoring.json` (0600, it holds notification secrets).
//! Each check result ("beat") is appended to `data_dir/monitoring/{id}.jsonl` and status changes
//! to `{id}.events.jsonl`; both keep [`RETENTION_DAYS`] and are read back at startup.

pub mod api;
mod checks;
pub mod model;
pub mod notify;

use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use tokio::{io::AsyncWriteExt, sync::RwLock};

use crate::AppState;
use model::{Monitor, Store};
use notify::{Alert, Event};

pub const RETENTION_DAYS: i64 = 30;
const RETENTION: i64 = RETENTION_DAYS * 86_400;
const MAX_EVENTS: usize = 500;

pub const DOWN: u8 = 0;
pub const UP: u8 = 1;
pub const PENDING: u8 = 2;
pub const MAINTENANCE: u8 = 3;

pub fn status_name(s: u8) -> &'static str {
    match s {
        DOWN => "down",
        UP => "up",
        PENDING => "pending",
        MAINTENANCE => "maintenance",
        _ => "unknown",
    }
}

pub fn now() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

/// One check result: unix time, status, response time in ms (0 when none).
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Beat(pub i64, pub u8, pub u32);

/// A change between up and down, with the reason.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StatusEvent {
    pub t: i64,
    pub s: u8,
    pub msg: String,
    #[serde(default, skip_serializing_if = "is_false")]
    deferred: bool,
}

fn is_false(value: &bool) -> bool {
    !value
}

#[derive(Deserialize, Serialize)]
#[serde(untagged)]
enum HistoryEntry {
    Status(StatusEvent),
    Notice { notice_sent_for: i64 },
}

impl Live {
    /// Keep a deferred first outage pending through a hub restart, without adding a fake
    /// up/down event to history. An already reported outage is never re-announced.
    fn take_deferred_notice(&mut self, status: u8, muted: bool) -> Option<i64> {
        if status != DOWN || muted {
            return None;
        }
        let event = self.events.back_mut().filter(|e| e.s == DOWN && e.deferred)?;
        event.deferred = false;
        Some(event.t)
    }
}

#[derive(Default)]
pub struct Live {
    pub beats: VecDeque<Beat>,
    pub events: VecDeque<StatusEvent>,
    pub message: String,
    pub fails: u32,
    /// Last up/down state, which decides whether a new result is news.
    pub last_definite: Option<u8>,
    pub down_since: Option<i64>,
    pub cert_days: Option<i64>,
    cert_warned: Option<i64>,
}

impl Live {
    pub fn last(&self) -> Option<&Beat> {
        self.beats.back()
    }

    /// Share of up beats since `since`, ignoring pending and maintenance. None without data.
    pub fn uptime(&self, since: i64) -> Option<f64> {
        let (mut up, mut down) = (0u32, 0u32);
        for b in self.beats.iter().rev().take_while(|b| b.0 >= since) {
            match b.1 {
                UP => up += 1,
                DOWN => down += 1,
                _ => {}
            }
        }
        (up + down > 0).then(|| f64::from(up) / f64::from(up + down) * 100.0)
    }

    pub fn avg_ms(&self, since: i64) -> Option<f64> {
        let (mut sum, mut n) = (0u64, 0u64);
        for b in self.beats.iter().rev().take_while(|b| b.0 >= since) {
            if b.1 == UP && b.2 > 0 {
                sum += u64::from(b.2);
                n += 1;
            }
        }
        (n > 0).then(|| sum as f64 / n as f64)
    }
}

pub struct Monitoring {
    path: PathBuf,
    dir: PathBuf,
    pub store: RwLock<Store>,
    pub live: RwLock<HashMap<String, Live>>,
    tasks: Mutex<HashMap<String, tokio::task::AbortHandle>>,
    started: std::sync::atomic::AtomicBool,
    clients: checks::Clients,
    /// Last delivery error per notifier, shown next to the channel in the panel.
    pub notify_errors: Mutex<HashMap<String, (i64, String)>>,
    /// Public status page answers, cached briefly so the page can't be used to load the hub.
    pub public_cache: Mutex<HashMap<String, (Instant, serde_json::Value)>>,
}

impl Monitoring {
    pub fn load(data_dir: &Path) -> anyhow::Result<Self> {
        let path = data_dir.join("monitoring.json");
        let dir = data_dir.join("monitoring");
        let store: Store = match std::fs::read_to_string(&path) {
            Ok(s) => serde_json::from_str(&s)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Store::default(),
            Err(e) => return Err(e.into()),
        };
        crate::lang::set(&store.language);
        let cutoff = now() - RETENTION;
        let mut live = HashMap::new();
        for m in &store.monitors {
            live.insert(m.id.clone(), load_live(&dir, &m.id, cutoff));
        }
        Ok(Self {
            path,
            dir,
            store: RwLock::new(store),
            live: RwLock::new(live),
            tasks: Mutex::default(),
            started: false.into(),
            clients: checks::Clients::new()?,
            notify_errors: Mutex::default(),
            public_cache: Mutex::default(),
        })
    }

    /// Starts checking every monitor. Called once on the hub.
    pub async fn start(&self, state: &AppState) {
        self.started.store(true, std::sync::atomic::Ordering::SeqCst);
        let monitors = self.store.read().await.monitors.clone();
        if !monitors.is_empty() {
            tracing::info!("monitoring {} targets", monitors.len());
        }
        state.cron.start(state).await;
        for (i, m) in monitors.iter().enumerate() {
            // Spread the first checks out so a restart doesn't fire them all at once.
            let delay = Duration::from_millis((i as u64 * 700) % (m.interval.min(30) * 1000));
            self.schedule(state, m, delay);
        }
    }

    pub async fn save(&self, store: &Store) -> anyhow::Result<()> {
        let bytes = serde_json::to_vec_pretty(store)?;
        let path = self.path.clone();
        tokio::task::spawn_blocking(move || crate::setup::write_private(&path, &bytes)).await??;
        Ok(())
    }

    pub fn schedule(&self, state: &AppState, m: &Monitor, delay: Duration) {
        let mut tasks = self.tasks.lock().unwrap();
        if let Some(h) = tasks.remove(&m.id) {
            h.abort();
        }
        if m.paused || !self.started.load(std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        let st = state.clone();
        let id = m.id.clone();
        let h = tokio::spawn(async move {
            tokio::time::sleep(delay).await;
            run_loop(st, id).await;
        });
        tasks.insert(m.id.clone(), h.abort_handle());
    }

    /// Event-driven deadline uses the same scheduler registry as the pull monitors.
    pub fn schedule_cron(&self, state: &AppState, id: &str, deadline: Option<i64>, delay: Duration) {
        let key = format!("cron:{id}");
        let mut tasks = self.tasks.lock().unwrap();
        if let Some(handle) = tasks.remove(&key) {
            handle.abort();
        }
        if let Some(due) = deadline {
            let st = state.clone();
            let id = id.to_owned();
            let handle = tokio::spawn(async move {
                if !delay.is_zero() {
                    tokio::time::sleep(delay).await;
                }
                crate::cron::wait_until_due(st, id, due).await;
            });
            tasks.insert(key, handle.abort_handle());
        }
    }

    pub fn unschedule(&self, id: &str) {
        if let Some(h) = self.tasks.lock().unwrap().remove(id) {
            h.abort();
        }
    }

    /// Forgets a deleted monitor's history.
    pub async fn forget(&self, id: &str) {
        self.unschedule(id);
        self.live.write().await.remove(id);
        let _ = tokio::fs::remove_file(self.dir.join(format!("{id}.jsonl"))).await;
        let _ = tokio::fs::remove_file(self.dir.join(format!("{id}.events.jsonl"))).await;
    }

    pub async fn monitor(&self, id: &str) -> Option<Monitor> {
        self.store.read().await.monitors.iter().find(|m| m.id == id).cloned()
    }

    /// Titles and end times of maintenance windows covering `monitor` right now.
    pub fn maintenance_for(store: &Store, monitor: &str, t: i64) -> Vec<(String, Option<i64>)> {
        store
            .maintenance
            .iter()
            .filter(|w| w.covers(monitor, t))
            .map(|w| (w.title.clone(), w.schedule.ends_at(t)))
            .collect()
    }

    async fn record(&self, state: &AppState, m: &Monitor, out: checks::Outcome) {
        let t = now();
        let (in_maintenance, muted, notifiers) = {
            let store = self.store.read().await;
            let notifiers: Vec<model::Notifier> = store
                .notifiers
                .iter()
                .filter(|n| m.notifiers.contains(&n.id))
                .cloned()
                .collect();
            (
                store.maintenance.iter().any(|w| w.covers(&m.id, t)),
                store
                    .quiet_maintenance
                    .iter()
                    .any(|w| !w.monitors.is_empty() && w.covers(&m.id, t)),
                notifiers,
            )
        };

        let mut alerts = Vec::new();
        let mut live_map = self.live.write().await;
        let live = live_map.entry(m.id.clone()).or_default();

        let (mut status, ms, message) = match out {
            Ok(p) => {
                live.fails = 0;
                if let Some(days) = p.cert_days {
                    live.cert_days = Some(days);
                    if let Some(a) = cert_alert(live, m, days, t) {
                        alerts.push(a);
                    }
                }
                (UP, p.ms, p.message)
            }
            Err(e) => {
                live.fails = live.fails.saturating_add(1);
                let s = if live.fails <= m.retries && live.last_definite != Some(DOWN) {
                    PENDING
                } else {
                    DOWN
                };
                (s, 0, e)
            }
        };
        if in_maintenance {
            status = MAINTENANCE;
        }

        let beat = Beat(t, status, ms);
        live.beats.push_back(beat);
        live.message = message.clone();
        let mut lines = vec![(
            format!("{}.jsonl", m.id),
            serde_json::to_string(&beat).unwrap_or_default(),
        )];

        let alert = |event, text: String| Alert {
            event,
            monitor_id: m.id.clone(),
            monitor: m.name.clone(),
            kind: m.check.kind(),
            target: m.check.target(),
            message: text,
            time: t,
        };
        let event_log = format!("{}.events.jsonl", m.id);

        if matches!(status, UP | DOWN) && live.last_definite != Some(status) {
            let was = live.last_definite;
            let was_deferred = live.events.back().is_some_and(|e| e.s == DOWN && e.deferred);
            live.last_definite = Some(status);
            let ev = StatusEvent {
                t,
                s: status,
                msg: message.clone(),
                deferred: status == DOWN && muted,
            };
            lines.push((event_log.clone(), serde_json::to_string(&ev).unwrap_or_default()));
            live.events.push_back(ev);
            while live.events.len() > MAX_EVENTS {
                live.events.pop_front();
            }
            if status == DOWN {
                live.down_since = Some(t);
                if !muted {
                    alerts.push(alert(Event::Down, message.clone()));
                }
                tracing::warn!(monitor = %m.name, "down: {message}");
            } else if was == Some(DOWN) {
                let text = match live.down_since.take() {
                    Some(since) => tr!(
                        "{message} (was down for {})",
                        "{message} (war {} ausgefallen)",
                        human_duration(t - since)
                    ),
                    None => message.clone(),
                };
                if !muted && !was_deferred {
                    alerts.push(alert(Event::Up, text));
                }
                tracing::info!(monitor = %m.name, "up again");
            }
        }

        if let Some(since) = live.take_deferred_notice(status, muted) {
            lines.push((
                event_log,
                serde_json::to_string(&HistoryEntry::Notice { notice_sent_for: since }).unwrap_or_default(),
            ));
            alerts.push(alert(
                Event::Down,
                tr!(
                    "{message} (still down after maintenance; down for {})",
                    "{message} (nach der Wartung noch ausgefallen, seit {})",
                    human_duration(t - since)
                ),
            ));
        }

        // Once the oldest beat is six hours past retention, drop old beats and rewrite the file.
        let compact = live.beats.front().is_some_and(|b| b.0 < t - RETENTION - 6 * 3600);
        let snapshot = compact.then(|| {
            while live.beats.front().is_some_and(|b| b.0 < t - RETENTION) {
                live.beats.pop_front();
            }
            (live.beats.clone(), live.events.clone())
        });
        drop(live_map);

        if let Err(e) = self.append(&lines).await {
            tracing::warn!("could not write monitor history: {e}");
        }
        if let Some((beats, events)) = snapshot
            && let Err(e) = self.rewrite(&m.id, &beats, &events).await
        {
            tracing::warn!("could not compact monitor history: {e}");
        }

        self.public_cache.lock().unwrap().clear();
        for alert in alerts {
            self.notify(state, &notifiers, alert);
        }
    }

    async fn append(&self, lines: &[(String, String)]) -> std::io::Result<()> {
        tokio::fs::create_dir_all(&self.dir).await?;
        for (file, line) in lines {
            let mut f = tokio::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(self.dir.join(file))
                .await?;
            f.write_all(format!("{line}\n").as_bytes()).await?;
        }
        Ok(())
    }

    async fn rewrite(&self, id: &str, beats: &VecDeque<Beat>, events: &VecDeque<StatusEvent>) -> anyhow::Result<()> {
        let write = |name: String, body: String| {
            let path = self.dir.join(&name);
            let tmp = self.dir.join(format!("{name}.tmp"));
            async move {
                tokio::fs::write(&tmp, body).await?;
                tokio::fs::rename(&tmp, &path).await
            }
        };
        let mut b = String::new();
        for beat in beats {
            b.push_str(&serde_json::to_string(beat)?);
            b.push('\n');
        }
        write(format!("{id}.jsonl"), b).await?;
        let mut e = String::new();
        for ev in events {
            e.push_str(&serde_json::to_string(ev)?);
            e.push('\n');
        }
        write(format!("{id}.events.jsonl"), e).await?;
        Ok(())
    }

    pub fn notify(&self, state: &AppState, notifiers: &[model::Notifier], alert: Alert) {
        for n in notifiers {
            let st = state.clone();
            let n = n.clone();
            let alert = alert.clone();
            tokio::spawn(async move {
                let res = notify::send(&st, &n.channel, &alert).await;
                let mut errs = st.monitoring.notify_errors.lock().unwrap();
                match res {
                    Ok(()) => {
                        errs.remove(&n.id);
                    }
                    Err(e) => {
                        tracing::warn!(channel = %n.name, "notification failed: {e}");
                        errs.insert(n.id.clone(), (now(), e));
                    }
                }
            });
        }
    }
}

/// Warns when a certificate gets within the monitor's threshold, then again at 7, 3 and 1 days.
fn cert_alert(live: &mut Live, m: &Monitor, days: i64, t: i64) -> Option<Alert> {
    let model::Check::Http { cert_expiry_days, .. } = &m.check else {
        return None;
    };
    let threshold = i64::from(*cert_expiry_days);
    if threshold == 0 || days > threshold {
        live.cert_warned = None;
        return None;
    }
    let due = match live.cert_warned {
        None => true,
        Some(prev) => [7, 3, 1, 0].iter().any(|step| days <= *step && prev > *step),
    };
    if !due {
        return None;
    }
    live.cert_warned = Some(days);
    Some(Alert {
        event: Event::CertExpiring,
        monitor_id: m.id.clone(),
        monitor: m.name.clone(),
        kind: m.check.kind(),
        target: m.check.target(),
        message: if days < 0 {
            tr!("The TLS certificate has expired.", "Das TLS-Zertifikat ist abgelaufen.")
        } else {
            tr!(
                "The TLS certificate expires in {days} day{}.",
                "Das TLS-Zertifikat läuft in {days} Tag{} ab.",
                match (days, crate::lang::german()) {
                    (1, _) => "",
                    (_, true) => "en",
                    _ => "s",
                }
            )
        },
        time: t,
    })
}

pub fn human_duration(secs: i64) -> String {
    let secs = secs.max(0);
    let (d, h, m) = (secs / 86_400, secs % 86_400 / 3600, secs % 3600 / 60);
    if d > 0 {
        tr!("{d}d {h}h", "{d} Tg. {h} Std.")
    } else if h > 0 {
        tr!("{h}h {m}m", "{h} Std. {m} Min.")
    } else if m > 0 {
        tr!("{m}m", "{m} Min.")
    } else {
        tr!("{secs}s", "{secs} Sek.")
    }
}

fn load_live(dir: &Path, id: &str, cutoff: i64) -> Live {
    let read = |name: String| std::fs::read_to_string(dir.join(name)).unwrap_or_default();
    let beats: VecDeque<Beat> = read(format!("{id}.jsonl"))
        .lines()
        .filter_map(|l| serde_json::from_str::<Beat>(l).ok())
        .filter(|b| b.0 >= cutoff)
        .collect();
    let mut events: VecDeque<StatusEvent> = VecDeque::new();
    for line in read(format!("{id}.events.jsonl")).lines() {
        match serde_json::from_str::<HistoryEntry>(line) {
            Ok(HistoryEntry::Status(event)) if event.t >= cutoff => {
                events.push_back(event);
                if events.len() > MAX_EVENTS {
                    events.pop_front();
                }
            }
            Ok(HistoryEntry::Notice { notice_sent_for }) => {
                if let Some(event) = events.back_mut().filter(|e| e.t == notice_sent_for && e.s == DOWN) {
                    event.deferred = false;
                }
            }
            _ => {}
        }
    }
    let last_definite = events.back().map(|e| e.s);
    let down_since = events.back().filter(|e| e.s == DOWN).map(|e| e.t);
    Live {
        message: events.back().map(|e| e.msg.clone()).unwrap_or_default(),
        beats,
        events,
        last_definite,
        down_since,
        ..Live::default()
    }
}

async fn run_loop(state: AppState, id: String) {
    loop {
        let Some(m) = state.monitoring.monitor(&id).await else {
            return;
        };
        if m.paused {
            return;
        }
        let started = Instant::now();
        let out = checks::run(&state, &m.check, Duration::from_secs(m.timeout)).await;
        state.monitoring.record(&state, &m, out).await;
        let wait = Duration::from_secs(m.interval).saturating_sub(started.elapsed());
        tokio::time::sleep(wait.max(Duration::from_secs(1))).await;
    }
}

/// Runs one check without recording it, for "Test" in the monitor form.
pub async fn test_check(state: &AppState, m: &Monitor) -> checks::Outcome {
    checks::run(state, &m.check, Duration::from_secs(m.timeout)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn live(beats: &[(i64, u8, u32)]) -> Live {
        Live {
            beats: beats.iter().map(|&(t, s, ms)| Beat(t, s, ms)).collect(),
            ..Live::default()
        }
    }

    #[test]
    fn uptime_ignores_pending_and_maintenance() {
        let l = live(&[
            (1, UP, 10),
            (2, DOWN, 0),
            (3, PENDING, 0),
            (4, MAINTENANCE, 0),
            (5, UP, 30),
        ]);
        assert!((l.uptime(0).unwrap() - 66.666).abs() < 0.01);
        assert_eq!(l.uptime(5), Some(100.0));
        assert_eq!(l.uptime(6), None);
        assert_eq!(l.avg_ms(0), Some(20.0));
    }

    #[test]
    fn durations() {
        assert_eq!(human_duration(42), "42s");
        assert_eq!(human_duration(3 * 60), "3m");
        assert_eq!(human_duration(3600 + 120), "1h 2m");
        assert_eq!(human_duration(2 * 86_400 + 3600), "2d 1h");
    }

    #[test]
    fn deferred_notice_is_reported_only_after_a_current_failed_check() {
        let start = 100;
        let mut live = Live {
            events: [StatusEvent {
                t: start,
                s: DOWN,
                msg: "connection failed".into(),
                deferred: true,
            }]
            .into(),
            ..Live::default()
        };
        assert_eq!(live.take_deferred_notice(DOWN, true), None);
        assert_eq!(live.take_deferred_notice(MAINTENANCE, false), None);
        assert_eq!(live.take_deferred_notice(PENDING, false), None);
        assert_eq!(live.take_deferred_notice(UP, false), None);
        assert_eq!(live.take_deferred_notice(DOWN, false), Some(start));
        assert_eq!(live.take_deferred_notice(DOWN, false), None);
        assert_eq!(live.events.len(), 1);
    }

    #[test]
    fn notification_marker_survives_restart_without_a_fake_outage() {
        let dir = std::env::temp_dir().join(format!("nexus-deferred-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("m1.events.jsonl");
        let event = StatusEvent {
            t: 10,
            s: DOWN,
            msg: "refused".into(),
            deferred: true,
        };
        let row = serde_json::to_string(&event).unwrap();
        std::fs::write(&log, format!("{row}\n{{\"notice_sent_for\":9}}\n")).unwrap();
        assert_eq!(load_live(&dir, "m1", 0).take_deferred_notice(DOWN, false), Some(10));
        std::fs::write(&log, format!("{row}\n{{\"notice_sent_for\":10}}\n")).unwrap();
        let loaded = load_live(&dir, "m1", 0);
        assert_eq!(loaded.events.len(), 1);
        assert_eq!(loaded.down_since, Some(10));
        assert_eq!(loaded.last_definite, Some(DOWN));
        assert!(!loaded.events.back().unwrap().deferred);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn history_round_trip() {
        let dir = std::env::temp_dir().join(format!("nexus-mon-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let t = now();
        std::fs::write(
            dir.join("m1.jsonl"),
            format!(
                "[{},1,12]\n[{},0,0]\ngarbage\n[{},1,15]\n",
                t - RETENTION - 10,
                t - 20,
                t - 10
            ),
        )
        .unwrap();
        std::fs::write(
            dir.join("m1.events.jsonl"),
            format!("{{\"t\":{},\"s\":0,\"msg\":\"refused\"}}\n", t - 20),
        )
        .unwrap();
        let l = load_live(&dir, "m1", t - RETENTION);
        assert_eq!(l.beats.len(), 2, "old and broken lines are skipped");
        assert_eq!(l.last_definite, Some(DOWN));
        assert_eq!(l.down_since, Some(t - 20));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
