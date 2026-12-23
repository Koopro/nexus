//! The weekly report: one message with last week's outages, alerts, failed backups and updates
//! that wait, sent through the notification channels. Made from what the hub keeps anyway;
//! nothing extra is recorded.
//!
//! Settings are in `data_dir/report.json`.

use std::{collections::BTreeMap, path::PathBuf, time::Duration};

use axum::{Json, extract::State, http::Method};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::Mutex;

use crate::{
    AppState,
    backup::model::Schedule,
    error::{AppError, AppResult},
    manage::{
        autoupdate::{Entry, EntryKind},
        update_alerts,
    },
    monitor::{
        DOWN, StatusEvent, UP, human_duration,
        notify::{Alert, Event},
        now,
    },
    nodes::LOCAL,
};

const WEEK: i64 = 7 * 86_400;
/// Names listed per topic; the rest is a number.
const NAMES: usize = 5;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub enabled: bool,
    /// Always weekly.
    pub schedule: Schedule,
    /// Notifier ids from monitoring.
    pub notifiers: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: false,
            schedule: Schedule {
                mode: "weekly".into(),
                time: "09:00".into(),
                days: vec![1],
                ..Default::default()
            },
            notifiers: Vec::new(),
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Data {
    settings: Settings,
    /// When the last report went out, or when it was turned on.
    last: i64,
}

pub struct Report {
    path: PathBuf,
    data: Mutex<Data>,
}

impl Report {
    pub fn load(data_dir: &std::path::Path) -> anyhow::Result<Self> {
        let path = data_dir.join("report.json");
        let data = match std::fs::read(&path) {
            Ok(b) => serde_json::from_slice(&b)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Data::default(),
            Err(e) => return Err(e.into()),
        };
        Ok(Self {
            path,
            data: Mutex::new(data),
        })
    }

    async fn save(&self, data: &Data) -> anyhow::Result<()> {
        crate::manage::write_private(&self.path, &serde_json::to_vec_pretty(data)?).await
    }
}

/// `n thing` or `n things`. German plurals are irregular, so each has its own word.
fn count(n: usize, one: &str) -> String {
    if !crate::lang::german() {
        return format!("{n} {one}{}", if n == 1 { "" } else { "s" });
    }
    let (single, many) = match one {
        "monitor" => ("Monitor", "Monitore"),
        "outage" => ("Ausfall", "Ausfälle"),
        "alert" => ("Alert", "Alerts"),
        "backup" => ("Backup", "Backups"),
        _ => ("Update", "Updates"),
    };
    format!("{n} {}", if n == 1 { single } else { many })
}

/// The first few names, then how many more there are.
fn some(names: &[String]) -> String {
    let mut s = names[..names.len().min(NAMES)].join(", ");
    if names.len() > NAMES {
        s.push_str(&tr!(" and {} more", " und {} weitere", names.len() - NAMES));
    }
    s
}

/// How often and how long a monitor was down since `from`. `events` are its changes, oldest first.
fn outages<'a>(events: impl Iterator<Item = &'a StatusEvent>, from: i64, to: i64) -> (usize, i64) {
    let (mut n, mut total, mut since) = (0, 0, None);
    for e in events {
        match e.s {
            DOWN => since = since.or(Some(e.t)),
            UP => {
                if let Some(s) = since.take()
                    && e.t > from
                {
                    n += 1;
                    total += e.t - s.max(from);
                }
            }
            _ => {}
        }
    }
    if let Some(s) = since {
        n += 1;
        total += to - s.max(from);
    }
    (n, total)
}

/// Images whose last word is "a new version is there".
fn waiting(entries: &[Entry]) -> Vec<String> {
    let mut last: BTreeMap<&str, bool> = BTreeMap::new();
    for e in entries {
        last.insert(&e.image, matches!(e.kind, EntryKind::Available | EntryKind::Held));
    }
    last.into_iter()
        .filter(|(_, open)| *open)
        .map(|(i, _)| i.to_owned())
        .collect()
}

/// (title, message) for the week that ends at `to`.
async fn write(st: &AppState, to: i64) -> (String, String) {
    let from = to - WEEK;
    let mut bad = vec![];
    let mut good = vec![];

    let names: Vec<(String, String)> = {
        let store = st.monitoring.store.read().await;
        store.monitors.iter().map(|m| (m.id.clone(), m.name.clone())).collect()
    };
    if !names.is_empty() {
        let live = st.monitoring.live.read().await;
        let mut down: Vec<(i64, usize, &str)> = names
            .iter()
            .filter_map(|(id, name)| {
                let (n, secs) = outages(live.get(id)?.events.iter(), from, to);
                (n > 0).then_some((secs, n, name.as_str()))
            })
            .collect();
        down.sort_unstable_by(|a, b| b.cmp(a));
        if down.is_empty() {
            good.push(tr!(
                "{} without an outage",
                "{} ohne Ausfall",
                count(names.len(), "monitor")
            ));
        } else {
            let total = down.iter().map(|d| d.1).sum();
            let list: Vec<String> = down
                .iter()
                .map(|(secs, n, name)| {
                    let times = if *n > 1 { format!("{n}×, ") } else { String::new() };
                    format!("{name} ({times}{})", human_duration(*secs))
                })
                .collect();
            bad.push(format!("🔴 {}: {}", count(total, "outage"), some(&list)));
        }
    }

    let mut fired: BTreeMap<String, usize> = BTreeMap::new();
    for e in st
        .alerts
        .events
        .read()
        .await
        .iter()
        .filter(|e| e.firing && e.time > from)
    {
        *fired.entry(crate::alerts::title(e)).or_default() += 1;
    }
    if !fired.is_empty() {
        let total = fired.values().sum();
        let mut list: Vec<(usize, String)> = fired.into_iter().map(|(k, n)| (n, k)).collect();
        list.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        let list: Vec<String> = list
            .into_iter()
            .map(|(n, k)| if n > 1 { format!("{k} ({n}×)") } else { k })
            .collect();
        bad.push(format!("⚠️ {}: {}", count(total, "alert"), some(&list)));
    }

    let (mut runs, mut failed) = (0, vec![]);
    for p in st.backups.plans.read().await.iter() {
        let week: Vec<_> = st
            .backups
            .history(&p.id)
            .into_iter()
            .filter(|r| r.finished > from)
            .collect();
        runs += week.len();
        let n = week.iter().filter(|r| !r.ok).count();
        if n > 0 {
            let now_ok = if week.last().is_some_and(|r| r.ok) {
                tr!(", fine again", ", geht wieder")
            } else {
                String::new()
            };
            failed.push(format!("{} ({n}×{now_ok})", p.name));
        }
    }
    if !failed.is_empty() {
        bad.push(tr!(
            "🔴 Failed backups: {}",
            "🔴 Fehlgeschlagene Backups: {}",
            some(&failed)
        ));
    } else if runs > 0 {
        good.push(tr!("{} done", "{} fertig", count(runs, "backup")));
    }

    let mut machines = vec![(LOCAL.to_string(), st.cfg.display_name())];
    machines.extend(st.registry.all().await.into_iter().map(|n| (n.id, n.name)));
    let many = machines.len() > 1;
    let histories =
        futures_util::future::join_all(machines.iter().map(|(id, _)| update_alerts::fetch(st, id, 0))).await;
    let mut updates = vec![];
    for ((_, name), h) in machines.iter().zip(histories) {
        for image in h.map(|(e, _)| waiting(&e)).unwrap_or_default() {
            updates.push(if many {
                tr!("{image} on {name}", "{image} auf {name}")
            } else {
                image
            });
        }
    }
    if let Some(v) = st.selfupdate.newer().await {
        updates.insert(0, format!("Nexus {v}"));
    }
    if !updates.is_empty() {
        let german = crate::lang::german();
        let wait = match (german, updates.len()) {
            (true, 1) => "wartet",
            (true, _) => "warten",
            _ => "waiting",
        };
        bad.push(format!(
            "⬆️ {} {wait}: {}",
            count(updates.len(), "update"),
            some(&updates)
        ));
    }

    let title = if bad.is_empty() {
        tr!("✅ Your week: everything ran", "✅ Deine Woche: alles lief")
    } else {
        tr!("📋 Your week with Nexus", "📋 Deine Woche mit Nexus")
    };
    if !good.is_empty() {
        bad.push(format!("✅ {}", good.join(", ")));
    }
    if bad.is_empty() {
        bad.push(tr!("Nothing to report.", "Nichts zu berichten."));
    }
    (title, bad.join("\n"))
}

async fn send(st: &AppState, s: &Settings, t: i64) {
    let (title, message) = write(st, t).await;
    let notifiers: Vec<_> = {
        let store = st.monitoring.store.read().await;
        let wanted = |id: &String| s.notifiers.contains(id);
        store.notifiers.iter().filter(|n| wanted(&n.id)).cloned().collect()
    };
    let alert = Alert {
        event: Event::Report,
        monitor_id: String::new(),
        monitor: title,
        kind: "report",
        target: st.cfg.display_name(),
        message,
        time: t,
    };
    st.monitoring.notify(st, &notifiers, alert);
}

/// Hub only: looks once a minute whether the report is due. One missed while the hub was off
/// goes out after the start.
pub fn start(state: &AppState) {
    let st = state.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(60)).await;
            let mut data = st.report.data.lock().await;
            let s = data.settings.clone();
            let t = now();
            if !s.enabled || s.schedule.next_after(data.last).is_none_or(|at| at > t) {
                continue;
            }
            data.last = t;
            if let Err(e) = st.report.save(&data).await {
                tracing::warn!("weekly report: {e:#}");
            }
            drop(data);
            send(&st, &s, t).await;
        }
    });
}

/// `/api/report`: GET the settings and what the report would say now, PUT the settings, POST to
/// send it right away.
pub async fn api(State(st): State<AppState>, method: Method, body: axum::body::Bytes) -> AppResult<Json<Value>> {
    let mut data = st.report.data.lock().await;
    if method == Method::PUT {
        let mut s: Settings = serde_json::from_slice(&body).map_err(|e| AppError::bad_request(e.to_string()))?;
        s.schedule.mode = "weekly".into();
        s.schedule.validate().map_err(AppError::bad_request)?;
        if s.enabled && s.notifiers.is_empty() {
            return Err(AppError::bad_request("pick at least one notification channel"));
        }
        // From now on, not for a time that has already passed.
        data.last = now();
        data.settings = s;
        st.report.save(&data).await?;
    } else if method == Method::POST {
        if data.settings.notifiers.is_empty() {
            return Err(AppError::bad_request("pick at least one notification channel"));
        }
        send(&st, &data.settings.clone(), now()).await;
    }
    let settings = data.settings.clone();
    let next = settings
        .enabled
        .then(|| settings.schedule.next_after(data.last))
        .flatten();
    drop(data);
    let (title, text) = write(&st, now()).await;
    Ok(Json(
        json!({ "settings": settings, "next": next, "title": title, "text": text }),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(t: i64, s: u8) -> StatusEvent {
        serde_json::from_value(json!({ "t": t, "s": s, "msg": "" })).unwrap()
    }

    #[test]
    fn outages_are_cut_to_the_week() {
        let list = [ev(50, DOWN), ev(150, UP), ev(200, DOWN), ev(260, UP), ev(900, DOWN)];
        // Began before the week, one inside, one still going.
        assert_eq!(outages(list.iter(), 100, 1000), (3, 50 + 60 + 100));
        assert_eq!(outages(list[..2].iter(), 200, 1000), (0, 0));
        assert_eq!(outages([].iter(), 0, 10), (0, 0));
    }

    #[test]
    fn only_open_updates_wait() {
        let e = |image: &str, kind: &str| -> Entry {
            serde_json::from_value(
                json!({ "seq": 1, "t": 1, "kind": kind, "image": image, "containers": [], "message": "" }),
            )
            .unwrap()
        };
        let list = [
            e("a", "available"),
            e("b", "available"),
            e("a", "updated"),
            e("c", "held"),
        ];
        assert_eq!(waiting(&list), ["b", "c"]);
    }

    #[test]
    fn long_lists_are_cut() {
        let l: Vec<String> = (1..=7).map(|i| i.to_string()).collect();
        assert_eq!(some(&l), "1, 2, 3, 4, 5 and 2 more");
        assert_eq!(count(1, "outage"), "1 outage");
        crate::lang::set("de");
        assert_eq!(some(&l), "1, 2, 3, 4, 5 und 2 weitere");
        assert_eq!(count(2, "outage"), "2 Ausfälle");
    }
}
