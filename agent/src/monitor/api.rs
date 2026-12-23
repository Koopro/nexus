//! Hub API for monitoring. Everything here needs a panel session, except the public status page.

use std::time::{Duration, Instant};

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, Query, State},
    routing::{get, post, put},
};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};

use super::{
    Beat, DOWN, Live, MAINTENANCE, Monitoring, PENDING, RETENTION_DAYS, UP,
    model::{Maintenance, Monitor, Notifier, Schedule, StatusPage, Store},
    notify::{Alert, Event},
    now, status_name,
};
use crate::{
    AppState,
    error::{AppError, AppResult},
};

/// Routes that need a signed-in panel session (the caller adds the auth layer).
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/monitors", get(list_monitors).post(create::<Monitor>))
        .route("/api/monitors/test", post(test_monitor))
        .route(
            "/api/monitors/{id}",
            get(monitor_detail).put(update::<Monitor>).delete(remove::<Monitor>),
        )
        .route("/api/monitors/{id}/history", get(monitor_history))
        .route("/api/monitors/{id}/pause", post(pause))
        .route("/api/notifiers", get(list::<Notifier>).post(create::<Notifier>))
        .route("/api/notifiers/test", post(test_notifier))
        .route("/api/notifiers/language", get(language).put(set_language))
        .route(
            "/api/notifiers/{id}",
            put(update::<Notifier>).delete(remove::<Notifier>),
        )
        .route("/api/maintenance", get(list_maintenance).post(create::<Maintenance>))
        .route(
            "/api/maintenance/quick",
            post(quick_maintenance).layer(DefaultBodyLimit::max(16 * 1024)),
        )
        .route(
            "/api/maintenance/{id}",
            put(update::<Maintenance>).delete(remove_maintenance),
        )
        .route("/api/status-pages", get(list::<StatusPage>).post(create::<StatusPage>))
        .route(
            "/api/status-pages/{id}",
            put(update::<StatusPage>).delete(remove::<StatusPage>),
        )
}

/// Routes anyone may call.
pub fn public_routes() -> Router<AppState> {
    Router::new().route("/api/public/status/{id}", get(public_status))
}

// ---------------------------------------------------------------------------------------------
// Generic list / create / update / delete

trait Item: Clone + serde::Serialize + DeserializeOwned + Send + Sync + 'static {
    const WHAT: &'static str;
    /// Ids are generated, except for status pages where the id is the chosen address.
    const OWN_ID: bool = false;
    fn id(&self) -> &str;
    fn set_id(&mut self, id: String);
    fn items(s: &Store) -> &Vec<Self>;
    fn items_mut(s: &mut Store) -> &mut Vec<Self>;
    fn prepare(&mut self, store: &Store, old: Option<&Self>) -> Result<(), String>;
    fn view(&self, _m: &Monitoring) -> Value {
        serde_json::to_value(self).unwrap_or_default()
    }
}

impl Item for Monitor {
    const WHAT: &'static str = "monitor";
    fn id(&self) -> &str {
        &self.id
    }
    fn set_id(&mut self, id: String) {
        self.id = id;
    }
    fn items(s: &Store) -> &Vec<Self> {
        &s.monitors
    }
    fn items_mut(s: &mut Store) -> &mut Vec<Self> {
        &mut s.monitors
    }
    fn prepare(&mut self, store: &Store, _old: Option<&Self>) -> Result<(), String> {
        self.validate(store)
    }
}

impl Item for Notifier {
    const WHAT: &'static str = "notification channel";
    fn id(&self) -> &str {
        &self.id
    }
    fn set_id(&mut self, id: String) {
        self.id = id;
    }
    fn items(s: &Store) -> &Vec<Self> {
        &s.notifiers
    }
    fn items_mut(s: &mut Store) -> &mut Vec<Self> {
        &mut s.notifiers
    }
    fn prepare(&mut self, _store: &Store, old: Option<&Self>) -> Result<(), String> {
        self.channel.keep_secrets(old.map(|o| &o.channel));
        self.validate()
    }
    fn view(&self, m: &Monitoring) -> Value {
        let mut v = serde_json::to_value(Notifier {
            channel: self.channel.redacted(),
            ..self.clone()
        })
        .unwrap_or_default();
        if let Some((t, e)) = m.notify_errors.lock().unwrap().get(&self.id) {
            v["last_error"] = json!({ "time": t, "message": e });
        }
        v
    }
}

impl Item for Maintenance {
    const WHAT: &'static str = "maintenance window";
    fn id(&self) -> &str {
        &self.id
    }
    fn set_id(&mut self, id: String) {
        self.id = id;
    }
    fn items(s: &Store) -> &Vec<Self> {
        &s.maintenance
    }
    fn items_mut(s: &mut Store) -> &mut Vec<Self> {
        &mut s.maintenance
    }
    fn prepare(&mut self, store: &Store, _old: Option<&Self>) -> Result<(), String> {
        self.validate(store)
    }
    fn view(&self, _m: &Monitoring) -> Value {
        let mut v = serde_json::to_value(self).unwrap_or_default();
        let t = now();
        v["active"] = json!(self.enabled && self.schedule.active_at(t));
        v["ends_at"] = json!(self.schedule.ends_at(t));
        v
    }
}

impl Item for StatusPage {
    const WHAT: &'static str = "status page";
    const OWN_ID: bool = true;
    fn id(&self) -> &str {
        &self.id
    }
    fn set_id(&mut self, id: String) {
        self.id = id;
    }
    fn items(s: &Store) -> &Vec<Self> {
        &s.status_pages
    }
    fn items_mut(s: &mut Store) -> &mut Vec<Self> {
        &mut s.status_pages
    }
    fn prepare(&mut self, store: &Store, _old: Option<&Self>) -> Result<(), String> {
        self.validate(store)
    }
}

/// Adds a channel and picks it in every monitor. Used when web push is turned on.
pub async fn store_notifier(st: &AppState, mut n: Notifier) -> AppResult<String> {
    n.id = new_id();
    n.validate().map_err(AppError::bad_request)?;
    let id = n.id.clone();
    let mut store = st.monitoring.store.write().await;
    let mut next = store.clone();
    next.notifiers.push(n);
    for m in &mut next.monitors {
        m.notifiers.push(id.clone());
    }
    st.monitoring.save(&next).await?;
    *store = next;
    Ok(id)
}

async fn language() -> Json<Value> {
    Json(json!({ "language": if crate::lang::german() { "de" } else { "en" } }))
}

#[derive(Deserialize)]
struct Language {
    language: String,
}

async fn set_language(State(st): State<AppState>, Json(l): Json<Language>) -> AppResult<Json<Value>> {
    store_language(&st, &l.language).await?;
    Ok(language().await)
}

/// The language of messages, also set once by the first setup.
pub async fn store_language(st: &AppState, language: &str) -> AppResult<()> {
    if !crate::lang::LANGUAGES.contains(&language) {
        return Err(AppError::bad_request("unknown language"));
    }
    let mut store = st.monitoring.store.write().await;
    let mut next = store.clone();
    next.language = language.into();
    st.monitoring.save(&next).await?;
    *store = next;
    crate::lang::set(language);
    Ok(())
}

pub fn new_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..12].to_string()
}

async fn list<T: Item>(State(st): State<AppState>) -> Json<Value> {
    let store = st.monitoring.store.read().await;
    Json(json!(
        T::items(&store)
            .iter()
            .map(|i| i.view(&st.monitoring))
            .collect::<Vec<_>>()
    ))
}

async fn create<T: Item>(State(st): State<AppState>, Json(mut item): Json<T>) -> AppResult<Json<Value>> {
    let mut store = st.monitoring.store.write().await;
    if !T::OWN_ID {
        item.set_id(new_id());
    }
    item.prepare(&store, None).map_err(AppError::bad_request)?;
    if T::items(&store).iter().any(|x| x.id() == item.id()) {
        return Err(AppError::bad_request(format!(
            "a {} with that address already exists",
            T::WHAT
        )));
    }
    let mut next = store.clone();
    T::items_mut(&mut next).push(item.clone());
    st.monitoring.save(&next).await?;
    *store = next;
    drop(store);
    after_change::<T>(&st, item.id()).await;
    tracing::info!("{} {} added", T::WHAT, item.id());
    Ok(Json(item.view(&st.monitoring)))
}

async fn update<T: Item>(
    State(st): State<AppState>,
    Path(id): Path<String>,
    Json(mut item): Json<T>,
) -> AppResult<Json<Value>> {
    let mut store = st.monitoring.store.write().await;
    let Some(pos) = T::items(&store).iter().position(|x| x.id() == id) else {
        return Err(AppError::not_found(format!("no such {}", T::WHAT)));
    };
    let old = T::items(&store)[pos].clone();
    item.set_id(id.clone());
    item.prepare(&store, Some(&old)).map_err(AppError::bad_request)?;
    let mut next = store.clone();
    T::items_mut(&mut next)[pos] = item.clone();
    st.monitoring.save(&next).await?;
    *store = next;
    drop(store);
    after_change::<T>(&st, &id).await;
    Ok(Json(item.view(&st.monitoring)))
}

async fn remove<T: Item>(State(st): State<AppState>, Path(id): Path<String>) -> AppResult<Json<Value>> {
    let mut store = st.monitoring.store.write().await;
    if !T::items(&store).iter().any(|x| x.id() == id) {
        return Err(AppError::not_found(format!("no such {}", T::WHAT)));
    }
    let mut next = store.clone();
    T::items_mut(&mut next).retain(|x| x.id() != id);
    // Drop references to what was deleted.
    for m in &mut next.monitors {
        m.notifiers.retain(|n| *n != id);
    }
    if T::WHAT == Monitor::WHAT {
        drop_window_target(&mut next.maintenance, &id);
        drop_window_target(&mut next.quiet_maintenance, &id);
    }
    for p in &mut next.status_pages {
        p.monitors.retain(|m| *m != id);
    }
    st.monitoring.save(&next).await?;
    *store = next;
    drop(store);
    if T::WHAT == Monitor::WHAT {
        st.monitoring.forget(&id).await;
    }
    st.monitoring.public_cache.lock().unwrap().clear();
    tracing::info!("{} {id} removed", T::WHAT);
    Ok(Json(json!({ "ok": true })))
}

async fn after_change<T: Item>(st: &AppState, id: &str) {
    st.monitoring.public_cache.lock().unwrap().clear();
    if T::WHAT == Monitor::WHAT
        && let Some(m) = st.monitoring.monitor(id).await
    {
        st.monitoring.schedule(st, &m, Duration::ZERO);
    }
}

// Quick maintenance changes notifications only; regular planned windows are unchanged.
const MAX_ACTIVE_QUICK_WINDOWS: usize = 32;
const MAX_QUICK_MONITORS: usize = 64;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct QuickMaintenance {
    title: String,
    monitors: Vec<String>,
    minutes: u32,
}

impl QuickMaintenance {
    fn window(self, t: i64, store: &Store) -> AppResult<Maintenance> {
        if self.monitors.is_empty() || self.monitors.len() > MAX_QUICK_MONITORS {
            return Err(AppError::bad_request("select 1 to 64 monitors"));
        }
        if !(5..=120).contains(&self.minutes) {
            return Err(AppError::bad_request("duration must be between 5 and 120 minutes"));
        }
        if self.title.chars().any(char::is_control) {
            return Err(AppError::bad_request("invalid maintenance title"));
        }
        let mut window = Maintenance {
            id: new_id(),
            title: self.title,
            monitors: self.monitors,
            schedule: Schedule::Once {
                start: t,
                end: t + i64::from(self.minutes) * 60,
            },
            enabled: true,
        };
        window.validate(store).map_err(AppError::bad_request)?;
        Ok(window)
    }
}

fn drop_window_target(windows: &mut Vec<Maintenance>, id: &str) {
    windows.retain_mut(|w| {
        if !w.monitors.iter().any(|m| m == id) {
            return true;
        }
        w.monitors.retain(|m| m != id);
        // Never widen a scoped window into all monitors when its last target is deleted.
        !w.monitors.is_empty()
    });
}

fn quiet_view(window: &Maintenance, monitoring: &Monitoring) -> Value {
    let mut view = window.view(monitoring);
    view["notify_only"] = json!(true);
    view
}

async fn list_maintenance(State(st): State<AppState>) -> Json<Value> {
    let store = st.monitoring.store.read().await;
    let t = now();
    Json(json!(
        store
            .quiet_maintenance
            .iter()
            .filter(|w| w.enabled && w.schedule.active_at(t))
            .map(|w| quiet_view(w, &st.monitoring))
            .chain(store.maintenance.iter().map(|w| w.view(&st.monitoring)))
            .collect::<Vec<_>>()
    ))
}

async fn quick_maintenance(State(st): State<AppState>, Json(body): Json<QuickMaintenance>) -> AppResult<Json<Value>> {
    // Match the service-pass save semantics: a disconnected requester must not leave the
    // file changed but the live configuration unchanged.
    tokio::spawn(async move {
        let t = now();
        let mut store = st.monitoring.store.write().await;
        let window = body.window(t, &store)?;
        let mut next = store.clone();
        next.quiet_maintenance.retain(|w| w.enabled && w.schedule.active_at(t));
        if next.quiet_maintenance.len() >= MAX_ACTIVE_QUICK_WINDOWS {
            return Err(AppError::bad_request("too many active quick maintenance windows"));
        }
        next.quiet_maintenance.push(window.clone());
        st.monitoring.save(&next).await?;
        *store = next;
        tracing::info!("quick maintenance {} started", window.id);
        Ok(Json(quiet_view(&window, &st.monitoring)))
    })
    .await
    .map_err(anyhow::Error::from)?
}

async fn remove_maintenance(State(st): State<AppState>, Path(id): Path<String>) -> AppResult<Json<Value>> {
    tokio::spawn(async move {
        let mut store = st.monitoring.store.write().await;
        let mut next = store.clone();
        next.maintenance.retain(|w| w.id != id);
        next.quiet_maintenance.retain(|w| w.id != id);
        if next.maintenance.len() == store.maintenance.len()
            && next.quiet_maintenance.len() == store.quiet_maintenance.len()
        {
            return Err(AppError::not_found("no such maintenance window"));
        }
        st.monitoring.save(&next).await?;
        *store = next;
        st.monitoring.public_cache.lock().unwrap().clear();
        tracing::info!("maintenance {id} removed");
        Ok(Json(json!({ "ok": true })))
    })
    .await
    .map_err(anyhow::Error::from)?
}

// ---------------------------------------------------------------------------------------------
// Monitors

fn summary(m: &Monitor, live: Option<&Live>, store: &Store, t: i64, beats: usize) -> Value {
    let empty = Live::default();
    let l = live.unwrap_or(&empty);
    let maintenance = Monitoring::maintenance_for(store, &m.id, t);
    let status = if m.paused {
        "paused"
    } else if !maintenance.is_empty() {
        "maintenance"
    } else {
        l.last().map_or("unknown", |b| status_name(b.1))
    };
    let mut v = serde_json::to_value(m).unwrap_or_default();
    let recent: Vec<&Beat> = l.beats.iter().rev().take(beats).collect();
    v["kind"] = json!(m.check.kind());
    v["target"] = json!(m.check.target());
    v["status"] = json!(status);
    v["message"] = json!(l.message);
    v["last_check"] = json!(l.last().map(|b| b.0));
    v["ms"] = json!(l.last().filter(|b| b.1 == UP).map(|b| b.2));
    v["uptime_24h"] = json!(l.uptime(t - 86_400));
    v["uptime_30d"] = json!(l.uptime(t - 30 * 86_400));
    v["avg_ms_24h"] = json!(l.avg_ms(t - 86_400).map(f64::round));
    v["cert_days"] = json!(l.cert_days);
    v["down_since"] = json!(l.down_since);
    v["maintenance"] = json!(
        maintenance
            .iter()
            .map(|(title, ends)| json!({"title": title, "ends_at": ends}))
            .chain(
                store
                    .quiet_maintenance
                    .iter()
                    .filter(|w| !w.monitors.is_empty() && w.covers(&m.id, t))
                    .map(|w| json!({"title": w.title, "ends_at": w.schedule.ends_at(t), "notify_only": true}))
            )
            .collect::<Vec<_>>()
    );
    v["beats"] = json!(recent.into_iter().rev().collect::<Vec<_>>());
    v
}

async fn list_monitors(State(st): State<AppState>) -> Json<Value> {
    let store = st.monitoring.store.read().await;
    let live = st.monitoring.live.read().await;
    let t = now();
    Json(json!(
        store
            .monitors
            .iter()
            .map(|m| summary(m, live.get(&m.id), &store, t, 50))
            .collect::<Vec<_>>()
    ))
}

async fn monitor_detail(State(st): State<AppState>, Path(id): Path<String>) -> AppResult<Json<Value>> {
    let store = st.monitoring.store.read().await;
    let m = store
        .monitors
        .iter()
        .find(|m| m.id == id)
        .ok_or_else(|| AppError::not_found("no such monitor"))?;
    let live = st.monitoring.live.read().await;
    let l = live.get(&id);
    let t = now();
    let mut v = summary(m, l, &store, t, 100);
    if let Some(l) = l {
        v["uptime_7d"] = json!(l.uptime(t - 7 * 86_400));
        v["avg_ms_7d"] = json!(l.avg_ms(t - 7 * 86_400).map(f64::round));
        v["events"] = json!(
            l.events
                .iter()
                .rev()
                .take(100)
                .map(|e| json!({
                    "time": e.t, "status": status_name(e.s), "message": e.msg,
                }))
                .collect::<Vec<_>>()
        );
    }
    Ok(Json(v))
}

#[derive(Deserialize)]
struct HistoryQuery {
    #[serde(default)]
    range: Option<String>,
}

/// Response times and up/down counts in up to 180 buckets over the range.
async fn monitor_history(
    State(st): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<HistoryQuery>,
) -> AppResult<Json<Value>> {
    let span: i64 = match q.range.as_deref().unwrap_or("24h") {
        "1h" => 3600,
        "24h" => 86_400,
        "7d" => 7 * 86_400,
        "30d" => RETENTION_DAYS * 86_400,
        _ => return Err(AppError::bad_request("range must be 1h, 24h, 7d or 30d")),
    };
    let live = st.monitoring.live.read().await;
    let l = live.get(&id).ok_or_else(|| AppError::not_found("no such monitor"))?;
    let t = now();
    Ok(Json(bucketize(&l.beats, t - span, t, 180)))
}

fn bucketize(beats: &std::collections::VecDeque<Beat>, from: i64, to: i64, n: i64) -> Value {
    let step = ((to - from) / n).max(1);
    // [sum ms, count ms, up, down, other]
    let mut acc = vec![[0u64; 5]; n as usize];
    for b in beats.iter().rev().take_while(|b| b.0 >= from) {
        let i = ((b.0 - from) / step).clamp(0, n - 1) as usize;
        let a = &mut acc[i];
        match b.1 {
            UP => {
                a[2] += 1;
                if b.2 > 0 {
                    a[0] += u64::from(b.2);
                    a[1] += 1;
                }
            }
            DOWN => a[3] += 1,
            _ => a[4] += 1,
        }
    }
    let points: Vec<Value> = acc
        .iter()
        .enumerate()
        .map(|(i, a)| {
            let avg = (a[1] > 0).then(|| (a[0] as f64 / a[1] as f64).round());
            json!([from + i as i64 * step, avg, a[2], a[3], a[4]])
        })
        .collect();
    json!({ "from": from, "to": to, "step": step, "points": points })
}

#[derive(Deserialize)]
struct PauseBody {
    paused: bool,
}

async fn pause(
    State(st): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<PauseBody>,
) -> AppResult<Json<Value>> {
    let mut store = st.monitoring.store.write().await;
    let mut next = store.clone();
    let m = next
        .monitors
        .iter_mut()
        .find(|m| m.id == id)
        .ok_or_else(|| AppError::not_found("no such monitor"))?;
    m.paused = body.paused;
    let m = m.clone();
    st.monitoring.save(&next).await?;
    *store = next;
    drop(store);
    st.monitoring.schedule(&st, &m, Duration::ZERO);
    st.monitoring.public_cache.lock().unwrap().clear();
    Ok(Json(json!({ "ok": true })))
}

async fn test_monitor(State(st): State<AppState>, Json(mut m): Json<Monitor>) -> AppResult<Json<Value>> {
    {
        let store = st.monitoring.store.read().await;
        m.validate(&store).map_err(AppError::bad_request)?;
    }
    Ok(Json(match super::test_check(&st, &m).await {
        Ok(p) => json!({ "ok": true, "ms": p.ms, "message": p.message, "cert_days": p.cert_days }),
        Err(e) => json!({ "ok": false, "message": e }),
    }))
}

async fn test_notifier(State(st): State<AppState>, Json(mut n): Json<Notifier>) -> AppResult<Json<Value>> {
    {
        let store = st.monitoring.store.read().await;
        let old = store.notifiers.iter().find(|x| !n.id.is_empty() && x.id == n.id);
        n.prepare(&store, old).map_err(AppError::bad_request)?;
    }
    let alert = Alert {
        event: Event::Test,
        monitor_id: String::new(),
        monitor: String::new(),
        kind: "test",
        target: String::new(),
        message: String::new(),
        time: now(),
    };
    super::notify::send(&st, &n.channel, &alert)
        .await
        .map_err(AppError::bad_request)?;
    Ok(Json(json!({ "ok": true })))
}

// ---------------------------------------------------------------------------------------------
// Public status page

const PUBLIC_DAYS: i64 = 30;

/// Only names, states and percentages. No addresses, URLs or error messages, since those would
/// describe the network to anyone who finds the page.
async fn public_status(State(st): State<AppState>, Path(id): Path<String>) -> AppResult<Json<Value>> {
    if let Some((at, v)) = st.monitoring.public_cache.lock().unwrap().get(&id)
        && at.elapsed() < Duration::from_secs(15)
    {
        return Ok(Json(v.clone()));
    }
    let store = st.monitoring.store.read().await;
    let page = store
        .status_pages
        .iter()
        .find(|p| p.id == id)
        .ok_or_else(|| AppError::not_found("no such status page"))?;
    let live = st.monitoring.live.read().await;
    let t = now();
    let today = t.div_euclid(86_400);
    let mut worst = 0u8; // 0 ok, 1 maintenance, 2 degraded, 3 down
    let mut windows = Vec::new();
    let monitors: Vec<Value> = page
        .monitors
        .iter()
        .filter_map(|mid| store.monitors.iter().find(|m| &m.id == mid))
        .map(|m| {
            let empty = Live::default();
            let l = live.get(&m.id).unwrap_or(&empty);
            let maint = Monitoring::maintenance_for(&store, &m.id, t);
            for (title, ends) in &maint {
                if !windows.iter().any(|(t2, _): &(String, Option<i64>)| t2 == title) {
                    windows.push((title.clone(), *ends));
                }
            }
            let status = if m.paused {
                "paused"
            } else if !maint.is_empty() {
                "maintenance"
            } else {
                l.last().map_or("unknown", |b| status_name(b.1))
            };
            worst = worst.max(match status {
                "down" => 3,
                "pending" => 2,
                "maintenance" => 1,
                _ => 0,
            });
            // Daily uptime for the last 30 days, oldest first.
            let mut days = vec![(0u32, 0u32); PUBLIC_DAYS as usize];
            for b in l.beats.iter().rev() {
                let age = today - b.0.div_euclid(86_400);
                if age >= PUBLIC_DAYS {
                    break;
                }
                let d = &mut days[(PUBLIC_DAYS - 1 - age) as usize];
                match b.1 {
                    UP => d.0 += 1,
                    DOWN => d.1 += 1,
                    _ => {}
                }
            }
            let days: Vec<Value> = days
                .iter()
                .map(|(u, d)| {
                    if u + d == 0 {
                        Value::Null
                    } else {
                        json!(f64::from(*u) / f64::from(u + d) * 100.0)
                    }
                })
                .collect();
            let recent: Vec<&str> = l
                .beats
                .iter()
                .rev()
                .take(40)
                .map(|b| match b.1 {
                    UP => "up",
                    DOWN => "down",
                    PENDING => "pending",
                    MAINTENANCE => "maintenance",
                    _ => "unknown",
                })
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            json!({
                "name": m.name,
                "status": status,
                "uptime_24h": l.uptime(t - 86_400),
                "uptime_30d": l.uptime(t - 30 * 86_400),
                "days": days,
                "recent": recent,
            })
        })
        .collect();
    let overall = ["operational", "maintenance", "degraded", "outage"][worst as usize];
    let v = json!({
        "title": page.title,
        "description": page.description,
        "status": overall,
        "monitors": monitors,
        "maintenance": windows.iter().map(|(title, ends)| json!({"title": title, "ends_at": ends})).collect::<Vec<_>>(),
        "updated": t,
    });
    st.monitoring
        .public_cache
        .lock()
        .unwrap()
        .insert(id, (Instant::now(), v.clone()));
    Ok(Json(v))
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use super::*;

    fn sample_store() -> Store {
        let monitor = |id| {
            serde_json::from_value::<Monitor>(json!({
                "id": id, "name": id, "type": "http", "url": "https://example.test"
            }))
            .unwrap()
        };
        Store {
            monitors: vec![monitor("a"), monitor("b")],
            ..Store::default()
        }
    }

    #[test]
    fn quick_maintenance_scope_and_time_are_bounded() {
        let store = sample_store();
        let request = |ids: &[&str], minutes| QuickMaintenance {
            title: "Test restart".into(),
            monitors: ids.iter().map(|id| id.to_string()).collect(),
            minutes,
        };
        for body in [
            request(&[], 30),
            request(&["missing"], 30),
            request(&["a"], 4),
            request(&["a"], 121),
        ] {
            assert!(body.window(100, &store).is_err());
        }
        let window = request(&["a", "a"], 5).window(100, &store).unwrap();
        assert_eq!(window.monitors, ["a"]);
        assert!(!window.covers("b", 100));
        assert!(window.covers("a", 399));
        assert!(!window.covers("a", 400));
    }

    #[test]
    fn removed_target_never_expands_a_scoped_window() {
        let store = sample_store();
        let make = |monitors| Maintenance {
            id: "window".into(),
            title: "Restart".into(),
            monitors,
            schedule: Schedule::Once { start: 100, end: 200 },
            enabled: true,
        };
        let mut windows = vec![make(vec!["a".into()]), make(vec!["a".into(), "b".into()]), make(vec![])];
        drop_window_target(&mut windows, "a");
        assert_eq!(windows.len(), 2);
        assert_eq!(windows[0].monitors, ["b"]);
        assert!(windows[1].monitors.is_empty());
        let mut next = store.clone();
        next.quiet_maintenance = vec![make(vec!["a".into()])];
        let saved = serde_json::to_value(next).unwrap();
        assert_eq!(saved["maintenance"], json!([]));
        assert_eq!(saved["quiet_maintenance"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn buckets_average_response_times() {
        let beats: VecDeque<Beat> = [
            Beat(0, UP, 10),
            Beat(5, UP, 30),
            Beat(10, DOWN, 0),
            Beat(15, PENDING, 0),
        ]
        .into();
        let v = bucketize(&beats, 0, 20, 2);
        assert_eq!(v["step"], 10);
        assert_eq!(v["points"][0], json!([0, 20.0, 2, 0, 0]));
        assert_eq!(v["points"][1], json!([10, null, 0, 1, 1]));
    }
}
