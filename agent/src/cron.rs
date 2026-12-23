//! Hub-only checks that receive a completion signal from an existing job; Nexus never runs it.

use std::{
    collections::{BTreeMap, BTreeSet},
    future::Future,
    io::Read,
    path::{Path as FsPath, PathBuf},
    time::Duration,
};

use axum::{
    Extension, Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, OriginalUri, Path, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post, put},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::{Mutex, Semaphore};

use crate::{
    AppState,
    auth::{Principal, token_matches},
    error::{AppError, AppResult},
    monitor::{
        self,
        notify::{Alert, Event},
    },
    setup::write_private,
    users::{Role, new_id},
};

const MAX_JOBS: usize = 64;
const MAX_CHANNELS: usize = 8;
const MAX_FILE: usize = 256 * 1024;
const MIN_INTERVAL: u64 = 60;
const MAX_INTERVAL: u64 = 30 * 86_400;
const MAX_GRACE: u64 = 7 * 86_400;
const MIN_REPORT_GAP: i64 = 5;
const RUN_AT: &str = "x-nexus-run-at";

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    name: String,
    interval: u64,
    grace: u64,
    notifiers: Vec<String>,
}

impl Settings {
    fn valid(&self) -> bool {
        !self.name.trim().is_empty()
            && self.name.len() <= 120
            && !self.name.chars().any(char::is_control)
            && (MIN_INTERVAL..=MAX_INTERVAL).contains(&self.interval)
            && self.grace <= MAX_GRACE
            && self.notifiers.len() <= MAX_CHANNELS
            && self
                .notifiers
                .iter()
                .all(|id| (12..=32).contains(&id.len()) && id.bytes().all(|c| c.is_ascii_hexdigit()))
            && self.notifiers.iter().collect::<BTreeSet<_>>().len() == self.notifiers.len()
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Health {
    Waiting,
    Current,
    Failed,
    Overdue,
}

impl Health {
    fn down(self) -> bool {
        matches!(self, Self::Failed | Self::Overdue)
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Job {
    settings: Settings,
    revision: String,
    digest: String,
    baseline: i64,
    last_report: Option<i64>,
    last_sender_time: Option<i64>,
    health: Health,
}

impl Job {
    fn deadline(&self) -> Option<i64> {
        (!self.health.down()).then(|| {
            self.last_report
                .unwrap_or(self.baseline)
                .max(self.baseline)
                .saturating_add((self.settings.interval + self.settings.grace) as i64)
        })
    }

    fn expire(&mut self, now: i64) -> bool {
        if self.deadline().is_some_and(|due| now >= due) {
            self.health = Health::Overdue;
            true
        } else {
            false
        }
    }

    fn report(&mut self, now: i64, sent_at: i64, next: Health) -> AppResult<Report> {
        if self.last_sender_time == Some(sent_at) {
            return Ok(Report::Duplicate);
        }
        if self.last_sender_time.is_some_and(|prior| sent_at < prior)
            || sent_at < now.saturating_sub(300)
            || sent_at > now.saturating_add(120)
        {
            return Err(AppError::new(
                StatusCode::CONFLICT,
                "completion time is stale or outside the clock window",
            ));
        }
        if self
            .last_report
            .is_some_and(|prior| now.saturating_sub(prior) < MIN_REPORT_GAP)
        {
            return Err(AppError::new(
                StatusCode::TOO_MANY_REQUESTS,
                "reports are limited to one every five seconds",
            ));
        }
        let was_down = self.health.down();
        self.health = next;
        self.last_report = Some(now);
        self.last_sender_time = Some(sent_at);
        Ok(Report::Changed(match (was_down, next.down()) {
            (false, true) => Some(Event::Down),
            (true, false) => Some(Event::Up),
            _ => None,
        }))
    }
}

enum Report {
    Duplicate,
    Changed(Option<Event>),
}

#[derive(Serialize)]
struct View {
    id: String,
    #[serde(flatten)]
    settings: Settings,
    revision: String,
    last_report: Option<i64>,
    next_due: Option<i64>,
    status: Health,
}

impl View {
    fn of(id: &str, job: &Job) -> Self {
        let next_due = job.deadline();
        Self {
            id: id.into(),
            settings: job.settings.clone(),
            revision: job.revision.clone(),
            last_report: job.last_report,
            next_due,
            status: if next_due.is_some_and(|due| due <= monitor::now()) {
                Health::Overdue
            } else {
                job.health
            },
        }
    }
}

type Records = BTreeMap<String, Job>;

pub struct Checks {
    path: PathBuf,
    records: Mutex<Option<Records>>,
    reports: Semaphore,
}

impl Checks {
    pub fn load(data_dir: &FsPath, hub_enabled: bool) -> Self {
        let path = data_dir.join("cron-checks.json");
        let records = if !hub_enabled {
            None
        } else {
            match read(&path) {
                Ok(jobs) => Some(jobs),
                Err(_) => {
                    tracing::warn!("cron checks unavailable: unreadable local store");
                    None
                }
            }
        };
        Self {
            path,
            records: Mutex::new(records),
            reports: Semaphore::new(16),
        }
    }

    async fn save(&self, records: &Records) -> AppResult<()> {
        let bytes = serde_json::to_vec(records).map_err(anyhow::Error::from)?;
        if bytes.len() > MAX_FILE {
            return Err(AppError::bad_request("cron check storage is full"));
        }
        let path = self.path.clone();
        let write = tokio::task::spawn_blocking(move || write_private(&path, &bytes));
        if !matches!(write.await, Ok(Ok(()))) {
            return Err(AppError::unavailable("cron checks could not be saved"));
        }
        Ok(())
    }

    pub async fn start(&self, state: &AppState) {
        if let Some(jobs) = self.records.lock().await.as_ref() {
            for (i, (id, job)) in jobs.iter().enumerate() {
                state
                    .monitoring
                    .schedule_cron(state, id, job.deadline(), Duration::from_secs(i as u64));
            }
        }
    }
}

fn read(path: &FsPath) -> anyhow::Result<Records> {
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(e) => return Err(e.into()),
    };
    let mut bytes = vec![];
    file.take((MAX_FILE + 1) as u64).read_to_end(&mut bytes)?;
    anyhow::ensure!(bytes.len() <= MAX_FILE, "cron check store too large");
    let records: Records = serde_json::from_slice(&bytes)?;
    anyhow::ensure!(
        records.len() <= MAX_JOBS
            && records.iter().all(|(id, job)| {
                valid_hex(id, 16) && valid_hex(&job.revision, 16) && valid_hex(&job.digest, 64) && job.settings.valid()
            }),
        "invalid cron check record"
    );
    Ok(records)
}

fn loaded(store: &Option<Records>) -> AppResult<&Records> {
    store
        .as_ref()
        .ok_or_else(|| AppError::unavailable("cron checks are unavailable"))
}

fn valid_hex(value: &str, len: usize) -> bool {
    value.len() == len && value.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

fn digest(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

fn new_token() -> String {
    let mut random = [0u8; 32];
    rand::fill(&mut random);
    hex::encode(random)
}

fn only_header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let values = headers.get_all(name);
    let mut parts = values.iter();
    let value = parts.next()?.to_str().ok()?;
    parts.next().is_none().then_some(value)
}

fn unauthorized() -> AppError {
    AppError::new(StatusCode::UNAUTHORIZED, "invalid cron check credential")
}

pub fn admin_routes() -> Router<AppState> {
    Router::new()
        .route("/api/cron-checks", get(list).post(create))
        .route("/api/cron-checks/{id}", put(update).delete(remove))
        .route("/api/cron-checks/{id}/rotate", post(rotate))
        .layer(DefaultBodyLimit::max(8 * 1024))
}

pub fn report_routes() -> Router<AppState> {
    Router::new()
        .route("/api/cron-checkin/{id}/{outcome}", post(checkin))
        .layer(DefaultBodyLimit::max(0))
}

fn session_admin(who: &Principal) -> AppResult<()> {
    match who {
        Principal::User(u) if u.role == Role::Admin => Ok(()),
        _ => Err(AppError::forbidden("a panel administrator session is required")),
    }
}

async fn validate_settings(st: &AppState, settings: &mut Settings) -> AppResult<()> {
    if !settings.valid() {
        return Err(AppError::bad_request(
            "invalid cron check name, timing or notification channels",
        ));
    }
    settings.name = settings.name.trim().into();
    let monitor = st.monitoring.store.read().await;
    if settings
        .notifiers
        .iter()
        .any(|id| !monitor.notifiers.iter().any(|n| n.id == *id))
    {
        return Err(AppError::bad_request("unknown notification channel"));
    }
    Ok(())
}

async fn list(State(st): State<AppState>) -> AppResult<Json<Vec<View>>> {
    let store = st.cron.records.lock().await;
    Ok(Json(
        loaded(&store)?.iter().map(|(id, job)| View::of(id, job)).collect(),
    ))
}

async fn complete<F, T>(future: F) -> AppResult<T>
where
    F: Future<Output = AppResult<T>> + Send + 'static,
    T: Send + 'static,
{
    // Do not cancel between persisting the private file and updating memory.
    tokio::spawn(future)
        .await
        .map_err(|_| AppError::unavailable("cron check operation interrupted"))?
}

fn credential_response(id: &str, job: &Job, token: &str) -> Response {
    let mut response = Json(serde_json::json!({ "job": View::of(id, job), "token": token })).into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

async fn create(
    State(st): State<AppState>,
    Extension(who): Extension<Principal>,
    Json(mut settings): Json<Settings>,
) -> AppResult<Response> {
    session_admin(&who)?;
    validate_settings(&st, &mut settings).await?;
    complete(async move {
        let mut guard = st.cron.records.lock().await;
        let mut next = loaded(&guard)?.clone();
        if next.len() >= MAX_JOBS {
            return Err(AppError::bad_request("too many cron checks"));
        }
        let token = new_token();
        let job = Job {
            settings,
            revision: new_id(),
            digest: digest(&token),
            baseline: monitor::now(),
            last_report: None,
            last_sender_time: None,
            health: Health::Waiting,
        };
        let id = loop {
            let id = new_id();
            if !next.contains_key(&id) {
                break id;
            }
        };
        let response = credential_response(&id, &job, &token);
        let deadline = job.deadline();
        next.insert(id.clone(), job);
        st.cron.save(&next).await?;
        *guard = Some(next);
        st.monitoring.schedule_cron(&st, &id, deadline, Duration::ZERO);
        Ok(response)
    })
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Revision {
    revision: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Edit {
    revision: String,
    settings: Settings,
}

fn writable<'a>(jobs: &'a mut Records, id: &str, revision: &str) -> AppResult<&'a mut Job> {
    let job = jobs
        .get_mut(id)
        .ok_or_else(|| AppError::not_found("unknown cron check"))?;
    if job.revision != revision {
        return Err(AppError::new(StatusCode::CONFLICT, "cron check configuration changed"));
    }
    Ok(job)
}

async fn update(
    State(st): State<AppState>,
    Extension(who): Extension<Principal>,
    Path(id): Path<String>,
    Json(mut body): Json<Edit>,
) -> AppResult<Json<View>> {
    session_admin(&who)?;
    validate_settings(&st, &mut body.settings).await?;
    complete(async move {
        let mut guard = st.cron.records.lock().await;
        let mut next = loaded(&guard)?.clone();
        let job = writable(&mut next, &id, &body.revision)?;
        if job.settings.interval != body.settings.interval || job.settings.grace != body.settings.grace {
            job.baseline = monitor::now();
        }
        job.settings = body.settings;
        job.revision = new_id();
        let deadline = job.deadline();
        let view = View::of(&id, job);
        st.cron.save(&next).await?;
        *guard = Some(next);
        st.monitoring.schedule_cron(&st, &id, deadline, Duration::ZERO);
        Ok(Json(view))
    })
    .await
}

async fn remove(
    State(st): State<AppState>,
    Extension(who): Extension<Principal>,
    Path(id): Path<String>,
    Json(body): Json<Revision>,
) -> AppResult<StatusCode> {
    session_admin(&who)?;
    complete(async move {
        let mut guard = st.cron.records.lock().await;
        let mut next = loaded(&guard)?.clone();
        writable(&mut next, &id, &body.revision)?;
        next.remove(&id);
        st.cron.save(&next).await?;
        *guard = Some(next);
        st.monitoring.schedule_cron(&st, &id, None, Duration::ZERO);
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}

async fn rotate(
    State(st): State<AppState>,
    Extension(who): Extension<Principal>,
    Path(id): Path<String>,
    Json(body): Json<Revision>,
) -> AppResult<Response> {
    session_admin(&who)?;
    complete(async move {
        let mut guard = st.cron.records.lock().await;
        let mut next = loaded(&guard)?.clone();
        let job = writable(&mut next, &id, &body.revision)?;
        let token = new_token();
        job.digest = digest(&token);
        job.revision = new_id();
        let response = credential_response(&id, job, &token);
        st.cron.save(&next).await?;
        *guard = Some(next);
        Ok(response)
    })
    .await
}

async fn checkin(
    State(st): State<AppState>,
    Path((id, outcome)): Path<(String, String)>,
    OriginalUri(uri): OriginalUri,
    headers: HeaderMap,
    body: Bytes,
) -> AppResult<StatusCode> {
    let Some(token) = only_header(&headers, header::AUTHORIZATION.as_str())
        .and_then(|value| value.strip_prefix("Bearer "))
        .filter(|value| valid_hex(value, 64))
        .filter(|_| valid_hex(&id, 16))
    else {
        return Err(unauthorized());
    };
    let target_digest = digest(token);
    if uri.query().is_some() || !body.is_empty() {
        return Err(AppError::bad_request("completion reports accept no query or body"));
    }
    let sender_time = only_header(&headers, RUN_AT)
        .filter(|value| (1..=12).contains(&value.len()) && value.bytes().all(|c| c.is_ascii_digit()))
        .and_then(|value| value.parse::<i64>().ok())
        .ok_or_else(|| AppError::bad_request("X-Nexus-Run-At must be a Unix timestamp in seconds"))?;
    let result = match outcome.as_str() {
        "success" => Health::Current,
        "failure" => Health::Failed,
        _ => return Err(AppError::bad_request("use success or failure")),
    };
    complete(async move {
        let _slot = st
            .cron
            .reports
            .try_acquire()
            .map_err(|_| AppError::new(StatusCode::TOO_MANY_REQUESTS, "too many concurrent reports"))?;
        let mut guard = st.cron.records.lock().await;
        let records = loaded(&guard)?;
        let Some(prior) = records
            .get(&id)
            .filter(|job| token_matches(&target_digest, &job.digest))
        else {
            return Err(unauthorized());
        };
        let mut job = prior.clone();
        let now = monitor::now();
        let event = match job.report(now, sender_time, result)? {
            Report::Duplicate => return Ok(StatusCode::NO_CONTENT),
            Report::Changed(event) => event,
        };
        let mut next = records.clone();
        next.insert(id.clone(), job.clone());
        st.cron.save(&next).await?;
        *guard = Some(next);
        st.monitoring.schedule_cron(&st, &id, job.deadline(), Duration::ZERO);
        if let Some(event) = event {
            notify(&st, &id, &job, event, now).await;
        }
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}

/// Called by the monitor scheduler. No timer is armed once a job is unhealthy.
pub async fn wait_until_due(st: AppState, id: String, deadline: i64) {
    // Recheck the deadline after waking because clock corrections and reports can move it.
    loop {
        let now = monitor::now();
        if now < deadline {
            tokio::time::sleep(Duration::from_secs(
                deadline.saturating_sub(now).min((MAX_INTERVAL + MAX_GRACE) as i64) as u64,
            ))
            .await;
        }
        let mut guard = st.cron.records.lock().await;
        let Ok(records) = loaded(&guard) else {
            return;
        };
        let Some(previous) = records.get(&id).filter(|job| job.deadline() == Some(deadline)) else {
            return;
        };
        let now = monitor::now();
        let mut job = previous.clone();
        if !job.expire(now) {
            continue;
        }
        let mut next = records.clone();
        next.insert(id.clone(), job.clone());
        // The schedule can be aborted, but not the durable commit. No write can be in flight
        // when management obtains this same lock to replace the scheduled task.
        if st.cron.save(&next).await.is_err() {
            drop(guard);
            tracing::warn!("could not persist an overdue cron check");
            tokio::time::sleep(Duration::from_secs(30)).await;
            continue;
        }
        *guard = Some(next);
        notify(&st, &id, &job, Event::Down, now).await;
        return;
    }
}

async fn notify(st: &AppState, id: &str, job: &Job, event: Event, now: i64) {
    if job.settings.notifiers.is_empty() {
        return;
    }
    let channels = st
        .monitoring
        .store
        .read()
        .await
        .notifiers
        .iter()
        .filter(|n| job.settings.notifiers.contains(&n.id))
        .cloned()
        .collect::<Vec<_>>();
    let message = match job.health {
        Health::Failed => tr!("The job reported a failure.", "Der Job hat einen Fehler gemeldet."),
        Health::Overdue => tr!(
            "No completion report arrived before the deadline.",
            "Bis zum Termin kam keine Fertigmeldung."
        ),
        _ => tr!(
            "The job reported a successful completion.",
            "Der Job hat sich fertig gemeldet."
        ),
    };
    st.monitoring.notify(
        st,
        &channels,
        Alert {
            event,
            monitor_id: id.into(),
            monitor: job.settings.name.clone(),
            kind: "cron",
            target: "Cron check".into(),
            message,
            time: now,
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job() -> Job {
        Job {
            settings: Settings {
                name: "Fixture".into(),
                interval: 60,
                grace: 15,
                notifiers: vec![],
            },
            revision: "a".repeat(16),
            digest: digest(&"a".repeat(64)),
            baseline: 100,
            last_report: None,
            last_sender_time: None,
            health: Health::Waiting,
        }
    }

    #[test]
    fn exact_deadline_and_state_changes_emit_once() {
        let mut j = job();
        assert_eq!(j.deadline(), Some(175));
        assert!(!j.expire(174));
        assert!(j.expire(175));
        assert!(!j.expire(176));
        assert!(matches!(
            j.report(190, 188, Health::Current).unwrap(),
            Report::Changed(Some(Event::Up))
        ));
        assert_eq!(j.deadline(), Some(265));
        assert!(matches!(
            j.report(260, 260, Health::Failed).unwrap(),
            Report::Changed(Some(Event::Down))
        ));
        assert!(matches!(
            j.report(270, 270, Health::Failed).unwrap(),
            Report::Changed(None)
        ));
        assert_eq!(j.deadline(), None);
    }

    #[test]
    fn duplicate_stale_future_and_rate_limited_reports_do_not_extend_deadline() {
        let mut j = job();
        assert!(matches!(
            j.report(130, 130, Health::Current).unwrap(),
            Report::Changed(None)
        ));
        let due = j.deadline();
        assert!(matches!(j.report(140, 130, Health::Failed).unwrap(), Report::Duplicate));
        for (now, sent_at, status) in [
            (131, 131, StatusCode::TOO_MANY_REQUESTS),
            (140, 129, StatusCode::CONFLICT),
            (140, 261, StatusCode::CONFLICT),
            (500, 140, StatusCode::CONFLICT),
        ] {
            assert!(matches!(j.report(now, sent_at, Health::Failed), Err(AppError(s, _)) if s == status));
        }
        assert_eq!(j.deadline(), due);
        assert_eq!(j.health, Health::Current);
    }

    #[test]
    fn credentials_are_scoped_and_never_appear_in_view() {
        let mut j = job();
        let first = new_token();
        let second = new_token();
        assert!(valid_hex(&first, 64));
        assert_ne!(first, second);
        j.digest = digest(&first);
        assert!(token_matches(&digest(&first), &j.digest));
        assert!(!token_matches(&digest(&second), &j.digest));
        let v = serde_json::to_string(&View::of(&"b".repeat(16), &j)).unwrap();
        assert!(!v.contains("digest") && !v.contains(&first));
    }

    #[test]
    fn duplicate_auth_headers_are_not_consumed() {
        let mut hm = HeaderMap::new();
        hm.insert(header::AUTHORIZATION, HeaderValue::from_static("Bearer first"));
        assert!(only_header(&hm, "authorization").is_some());
        hm.append(header::AUTHORIZATION, HeaderValue::from_static("Bearer second"));
        assert!(only_header(&hm, "authorization").is_none());
    }
}
