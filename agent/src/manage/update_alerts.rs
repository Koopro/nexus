//! Hub side of automatic updates: reads every machine's update history once a minute and sends
//! what's new to the notification channels set up for monitoring.
//!
//! Settings and the read position per machine are kept in `data_dir/update-alerts.json`.

use std::{collections::BTreeMap, path::PathBuf, time::Duration};

use axum::{Json, extract::State};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::Mutex;

use super::autoupdate::{Entry, EntryKind};
use crate::{
    AppState,
    error::{AppError, AppResult},
    monitor::notify::{Alert, Event},
    nodes::LOCAL,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Notifier ids from monitoring. Empty: no notifications.
    pub notifiers: Vec<String>,
    /// Say when a new image waits for containers set to "notify".
    pub available: bool,
    /// Say when containers were updated.
    pub updated: bool,
    /// Say when an update failed or was rolled back.
    pub problems: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            notifiers: Vec::new(),
            available: true,
            updated: true,
            problems: true,
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Data {
    settings: Settings,
    /// Machine id → last history seq handled.
    cursors: BTreeMap<String, u64>,
}

pub struct UpdateAlerts {
    path: PathBuf,
    data: Mutex<Data>,
}

impl UpdateAlerts {
    pub fn load(data_dir: &std::path::Path) -> anyhow::Result<Self> {
        let path = data_dir.join("update-alerts.json");
        let data = match std::fs::read_to_string(&path) {
            Ok(s) => serde_json::from_str(&s)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Data::default(),
            Err(e) => return Err(e.into()),
        };
        Ok(Self {
            path,
            data: Mutex::new(data),
        })
    }

    async fn save(&self, data: &Data) -> anyhow::Result<()> {
        super::write_private(&self.path, &serde_json::to_vec_pretty(data)?).await
    }
}

/// Fetches a machine's history after `after`: (entries oldest first, newest seq).
pub async fn fetch(state: &AppState, node: &str, after: u64) -> Result<(Vec<Entry>, u64), String> {
    if node == LOCAL {
        return Ok(state.manage.autoupdate.entries_after(after).await);
    }
    let n = state.registry.get(node).await.ok_or("machine removed")?;
    let res = state
        .http
        .get(format!("{}/api/v1/autoupdate/history?after={after}", n.url))
        .bearer_auth(&n.token)
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .map_err(|_| "unreachable".to_string())?;
    if !res.status().is_success() {
        // An older Nexus without automatic updates answers 404.
        return Err(format!("answered {}", res.status()));
    }
    #[derive(Deserialize)]
    struct Answer {
        entries: Vec<Entry>,
        latest: u64,
    }
    let mut a: Answer = res.json().await.map_err(|e| e.to_string())?;
    a.entries.reverse();
    Ok((a.entries, a.latest))
}

fn alert_for(machine: &str, e: &Entry) -> Alert {
    let (event, title) = match e.kind {
        EntryKind::Available | EntryKind::Held => (
            Event::Notice,
            tr!("⬆️ Update available: {}", "⬆️ Update verfügbar: {}", e.image),
        ),
        EntryKind::Updated => (Event::Notice, tr!("✅ Updated: {}", "✅ Aktualisiert: {}", e.image)),
        EntryKind::RolledBack => (
            Event::Warning,
            tr!("↩️ Update rolled back: {}", "↩️ Update zurückgenommen: {}", e.image),
        ),
        EntryKind::Failed => (
            Event::Warning,
            tr!("⚠️ Update failed: {}", "⚠️ Update fehlgeschlagen: {}", e.image),
        ),
    };
    let containers = if e.containers.is_empty() {
        String::new()
    } else {
        tr!("\nContainers: {}", "\nContainer: {}", e.containers.join(", "))
    };
    Alert {
        event,
        monitor_id: String::new(),
        monitor: title,
        kind: "container-update",
        target: tr!("on {machine}", "auf {machine}"),
        message: format!("{}{containers}", e.message),
        time: e.t,
    }
}

fn wanted(s: &Settings, kind: EntryKind) -> bool {
    match kind {
        EntryKind::Available | EntryKind::Held => s.available,
        EntryKind::Updated => s.updated,
        EntryKind::RolledBack | EntryKind::Failed => s.problems,
    }
}

async fn poll_once(state: &AppState) {
    let mut machines = vec![(LOCAL.to_string(), state.cfg.display_name())];
    machines.extend(state.registry.all().await.into_iter().map(|n| (n.id, n.name)));
    let ua = &state.manage.update_alerts;
    for (id, name) in machines {
        let cursor = ua.data.lock().await.cursors.get(&id).copied();
        let (entries, latest) = match fetch(state, &id, cursor.unwrap_or(u64::MAX)).await {
            Ok(r) => r,
            Err(e) => {
                tracing::debug!(machine = %name, "update history not read: {e}");
                continue;
            }
        };
        let mut data = ua.data.lock().await;
        let entries = match cursor {
            // A machine seen for the first time: start from now, don't replay its past.
            None => Vec::new(),
            // The machine lost its history (reinstalled): take what it has.
            Some(c) if latest < c => fetch(state, &id, 0).await.map(|r| r.0).unwrap_or_default(),
            Some(_) => entries,
        };
        data.cursors.insert(id.clone(), latest);
        let settings = data.settings.clone();
        let _ = ua.save(&data).await;
        drop(data);
        if settings.notifiers.is_empty() {
            continue;
        }
        let notifiers: Vec<_> = {
            let store = state.monitoring.store.read().await;
            store
                .notifiers
                .iter()
                .filter(|n| settings.notifiers.contains(&n.id))
                .cloned()
                .collect()
        };
        for e in entries.iter().filter(|e| wanted(&settings, e.kind)) {
            state.monitoring.notify(state, &notifiers, alert_for(&name, e));
        }
    }
}

/// Polls every machine once a minute. Hub only.
pub fn start(state: &AppState) {
    let st = state.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(60)).await;
            poll_once(&st).await;
        }
    });
}

pub async fn get(State(state): State<AppState>) -> Json<Value> {
    let data = state.manage.update_alerts.data.lock().await;
    Json(json!(data.settings))
}

pub async fn put(State(state): State<AppState>, Json(mut input): Json<Settings>) -> AppResult<Json<Value>> {
    input.notifiers.sort();
    input.notifiers.dedup();
    {
        let store = state.monitoring.store.read().await;
        if let Some(bad) = input
            .notifiers
            .iter()
            .find(|id| !store.notifiers.iter().any(|n| &n.id == *id))
        {
            return Err(AppError::bad_request(format!("unknown notification channel {bad}")));
        }
    }
    let ua = &state.manage.update_alerts;
    let mut data = ua.data.lock().await;
    data.settings = input;
    ua.save(&data).await?;
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alert_text() {
        let e = Entry {
            seq: 1,
            t: 0,
            kind: EntryKind::RolledBack,
            image: "nginx:latest".into(),
            containers: vec!["web".into()],
            message: "web stopped (exit code 1). Rolled back.".into(),
            from: None,
            to: None,
            reason: None,
        };
        let a = alert_for("Pi", &e);
        assert_eq!(a.event, Event::Warning);
        assert!(a.monitor.contains("nginx:latest"));
        assert!(a.message.contains("Containers: web"));
        assert!(!wanted(
            &Settings {
                problems: false,
                ..Default::default()
            },
            EntryKind::Failed
        ));
    }
}
