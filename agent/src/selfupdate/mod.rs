//! Updates Nexus itself: the hub looks for a new release, and one button installs it on every
//! linked machine and then on the hub.
//!
//! - The hub asks GitHub for the latest release (every `interval_hours`, or on demand).
//!   Agents never go online for this.
//! - On "Update", the hub downloads the signed checksum list and the archive for each CPU type
//!   it needs, checks the signature and the checksums, and sends each machine its archive.
//!   Machines without internet are updated too.
//! - Each machine checks the signature and checksum again with its own built-in key before it
//!   installs anything (see install.rs), so neither a changed download nor a stolen hub token
//!   can put foreign code on it.
//! - The hub goes last and refreshes the archives it hands out to new machines.

mod catalog;
mod holds;
pub mod install;
pub mod verify;

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use axum::{
    Extension, Json, Router,
    body::Body,
    extract::{Path as AxumPath, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post, put},
};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::{io::AsyncWriteExt, sync::Mutex, sync::RwLock};

use crate::{
    AppState, VERSION,
    auth::Principal,
    error::{AppError, AppResult},
    nodes::{LOCAL, Node},
    users::Role,
};
pub use catalog::SignedPlugins;
use holds::Holds;
use verify::PublicKey;

/// Public key the release workflow's signatures are checked against, set at build time from the
/// repository variable `NEXUS_UPDATE_KEY` (see docs/updating.md).
const BUILT_IN_KEY: Option<&str> = option_env!("NEXUS_UPDATE_KEY");
const DEFAULT_URL: &str = "https://api.github.com/repos/Koopro/nexus/releases/latest";
const SUMS: &str = "SHA256SUMS";
const SIG: &str = "SHA256SUMS.minisig";
/// How long a machine may take to come back with the new version.
const COME_BACK: Duration = Duration::from_secs(180);

/// `[update]` in nexus.toml.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateConfig {
    /// The hub looks for new releases on its own.
    #[serde(default = "yes")]
    pub check: bool,
    #[serde(default = "default_interval")]
    pub interval_hours: u64,
    /// GitHub API URL of the latest release.
    #[serde(default = "default_url")]
    pub url: String,
    /// minisign public key that releases must be signed with. Defaults to the built-in one.
    pub public_key: Option<String>,
    /// Let the hub install updates on this machine.
    #[serde(default = "yes")]
    pub allow_remote: bool,
}

impl Default for UpdateConfig {
    fn default() -> Self {
        Self {
            check: true,
            interval_hours: default_interval(),
            url: default_url(),
            public_key: None,
            allow_remote: true,
        }
    }
}

impl UpdateConfig {
    pub fn validate(&self) -> anyhow::Result<()> {
        if let Some(k) = &self.public_key {
            PublicKey::parse(k).map_err(|e| anyhow::anyhow!("[update] public_key: {e}"))?;
        }
        let url = reqwest::Url::parse(&self.url).map_err(|_| anyhow::anyhow!("[update] url is not a URL"))?;
        anyhow::ensure!(
            matches!(url.scheme(), "https" | "http"),
            "[update] url must start with https://"
        );
        anyhow::ensure!(self.interval_hours >= 1, "[update] interval_hours must be at least 1");
        Ok(())
    }

    fn key(&self) -> Option<PublicKey> {
        let text = self
            .public_key
            .as_deref()
            .or(BUILT_IN_KEY.filter(|k| !k.trim().is_empty()))?;
        match PublicKey::parse(text) {
            Ok(k) => Some(k),
            Err(e) => {
                tracing::warn!("update key unusable: {e}");
                None
            }
        }
    }
}

fn yes() -> bool {
    true
}
fn default_interval() -> u64 {
    12
}
fn default_url() -> String {
    DEFAULT_URL.into()
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Asset {
    name: String,
    url: String,
    size: u64,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Release {
    version: String,
    url: String,
    published: String,
    notes: String,
    /// Published, but the signed checksums are not uploaded yet: the release workflow is
    /// still running.
    #[serde(default)]
    building: bool,
    #[serde(skip_serializing)]
    assets: Vec<Asset>,
}

impl Release {
    fn asset(&self, name: &str) -> Option<&Asset> {
        self.assets.iter().find(|a| a.name == name)
    }
}

#[derive(Default, Clone, Serialize)]
struct Check {
    latest: Option<Release>,
    checked: Option<u64>,
    error: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
#[serde(rename_all = "lowercase")]
enum Step {
    Waiting,
    Installing,
    Restarting,
    Done,
    Failed,
}

#[derive(Clone, Serialize, Deserialize)]
struct NodeProgress {
    id: String,
    name: String,
    step: Step,
    #[serde(default)]
    message: String,
}

#[derive(Clone, Serialize, Deserialize)]
struct SkippedNode {
    id: String,
    name: String,
}

#[derive(Clone, Serialize, Deserialize, Default)]
struct Rollout {
    version: String,
    started: u64,
    finished: Option<u64>,
    nodes: Vec<NodeProgress>,
    // Optional on disk: older builds still read the original progress entries after rollback.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    held: Vec<SkippedNode>,
}

pub struct SelfUpdate {
    config_path: PathBuf,
    key: Option<PublicKey>,
    check: RwLock<Check>,
    rollout: RwLock<Option<Rollout>>,
    holds: RwLock<Holds>,
    /// One install or rollout at a time.
    busy: Arc<Mutex<()>>,
    /// Hub: the plugin packages of the latest release, once someone asked for them.
    plugins: Mutex<Option<SignedPlugins>>,
}

impl SelfUpdate {
    pub fn load(cfg: &crate::config::Config, config_path: &Path) -> Arc<Self> {
        let rollout = std::fs::read(rollout_path(&cfg.data_dir))
            .ok()
            .and_then(|b| serde_json::from_slice::<Rollout>(&b).ok())
            .map(finish_after_restart);
        if let Some(r) = &rollout {
            let _ = save_rollout(&cfg.data_dir, r);
        }
        Arc::new(Self {
            config_path: config_path.to_owned(),
            key: cfg.update.key(),
            check: RwLock::default(),
            rollout: RwLock::new(rollout),
            holds: RwLock::new(if cfg.panel.enabled {
                Holds::load(&cfg.data_dir)
            } else {
                Holds::Ready(BTreeSet::new())
            }),
            busy: Arc::default(),
            plugins: Mutex::default(),
        })
    }

    /// The version to update to, as of the last check.
    pub async fn newer(&self) -> Option<String> {
        let v = self.check.read().await.latest.as_ref()?.version.clone();
        verify::is_newer(&verify::parse_version(&v)?, VERSION).then_some(v)
    }

    /// Hub: look for new releases in the background.
    pub fn start(state: &AppState) {
        if !state.cfg.update.check {
            return;
        }
        let state = state.clone();
        tokio::spawn(async move {
            // Not right at startup: let the machine settle first.
            tokio::time::sleep(Duration::from_secs(60)).await;
            loop {
                check_now(&state).await;
                // A release whose files are still being built is looked at again soon.
                let building = state
                    .selfupdate
                    .check
                    .read()
                    .await
                    .latest
                    .as_ref()
                    .is_some_and(|l| l.building);
                let wait = if building {
                    600
                } else {
                    state.cfg.update.interval_hours * 3600
                };
                tokio::time::sleep(Duration::from_secs(wait)).await;
            }
        });
    }
}

/// After the hub restarted into the new version, close the rollout it was running.
fn finish_after_restart(mut r: Rollout) -> Rollout {
    if r.finished.is_some() {
        return r;
    }
    for n in &mut r.nodes {
        match (n.id == LOCAL, n.step) {
            (true, Step::Restarting) if r.version == VERSION => n.step = Step::Done,
            (true, Step::Restarting) => {
                n.step = Step::Failed;
                n.message = format!("still on {VERSION} after restarting");
            }
            (_, Step::Done | Step::Failed) => {}
            _ => {
                n.step = Step::Failed;
                n.message = "interrupted: the hub restarted".into();
            }
        }
    }
    r.finished = Some(now());
    r
}

fn rollout_path(data_dir: &Path) -> PathBuf {
    data_dir.join("update-rollout.json")
}

fn save_rollout(data_dir: &Path, r: &Rollout) -> anyhow::Result<()> {
    crate::setup::write_private(&rollout_path(data_dir), &serde_json::to_vec(r)?)
}

// ---------------------------------------------------------------------------------------------
// Looking for a release

#[derive(Deserialize)]
struct GhRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    draft: bool,
    assets: Vec<GhAsset>,
}

#[derive(Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
    size: u64,
}

async fn fetch_latest(state: &AppState) -> Result<Release, String> {
    let res = state
        .http
        .get(&state.cfg.update.url)
        .header("User-Agent", format!("nexus/{VERSION}"))
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("could not reach {}: {e}", host_of(&state.cfg.update.url)))?;
    if res.status() == StatusCode::NOT_FOUND {
        return Err("no release published yet".into());
    }
    if !res.status().is_success() {
        return Err(format!("the release server answered {}", res.status()));
    }
    let body = limited_bytes(res, 2 * 1024 * 1024).await?;
    let gh: GhRelease = serde_json::from_slice(&body).map_err(|e| format!("unexpected answer: {e}"))?;
    if gh.draft {
        return Err("the latest release is a draft".into());
    }
    let version = verify::parse_version(&gh.tag_name)
        .ok_or_else(|| format!("the latest release \"{}\" has no version number", gh.tag_name))?;
    let mut notes = gh.body.unwrap_or_default();
    if notes.len() > 4000 {
        let cut = (0..=4000).rev().find(|&i| notes.is_char_boundary(i)).unwrap_or(0);
        // End on a whole line, so no half-open Markdown is left behind.
        notes.truncate(notes[..cut].rfind('\n').unwrap_or(cut));
        notes.push_str("\n\n…");
    }
    let mut release = Release {
        version: version.to_string(),
        url: gh.html_url,
        published: gh.published_at.unwrap_or_default(),
        notes,
        building: false,
        assets: gh
            .assets
            .into_iter()
            .filter(|a| a.browser_download_url.starts_with("https://") || a.browser_download_url.starts_with("http://"))
            .map(|a| Asset {
                name: a.name,
                url: a.browser_download_url,
                size: a.size,
            })
            .collect(),
    };
    release.building = release.asset(SUMS).is_none() || release.asset(SIG).is_none();
    Ok(release)
}

fn host_of(url: &str) -> String {
    reqwest::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
        .unwrap_or_else(|| url.to_owned())
}

async fn check_now(state: &AppState) {
    let result = fetch_latest(state).await;
    let mut c = state.selfupdate.check.write().await;
    c.checked = Some(now());
    match result {
        Ok(r) => {
            if verify::is_newer(
                &semver::Version::parse(&r.version).unwrap_or(semver::Version::new(0, 0, 0)),
                VERSION,
            ) && c.latest.as_ref().is_none_or(|l| l.version != r.version)
            {
                tracing::info!("Nexus {} is available (this is {VERSION})", r.version);
            }
            c.latest = Some(r);
            c.error = None;
        }
        Err(e) => {
            tracing::debug!("update check failed: {e}");
            c.error = Some(e);
        }
    }
}

/// Reads a response body, refusing more than `max` bytes.
async fn limited_bytes(res: reqwest::Response, max: usize) -> Result<Vec<u8>, String> {
    if res.content_length().is_some_and(|l| l > max as u64) {
        return Err("the download is larger than expected".into());
    }
    let mut out = Vec::new();
    let mut stream = res.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| format!("download failed: {e}"))?;
        if out.len() + chunk.len() > max {
            return Err("the download is larger than expected".into());
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

// ---------------------------------------------------------------------------------------------
// What every machine says about itself (in /api/v1/info)

pub fn info_json(state: &AppState) -> Value {
    let blocker = install::blocker(state.cfg.update.allow_remote)
        .map(|(code, _)| code)
        .or(state.selfupdate.key.is_none().then_some("nokey"));
    json!({
        "arch": install::release_arch(),
        "can_install": blocker.is_none(),
        "blocker": blocker,
        "last": install::last_result(&state.cfg.data_dir),
    })
}

// ---------------------------------------------------------------------------------------------
// Agent: install what the hub sends

pub fn agent_routes() -> Router<AppState> {
    Router::new().route("/api/v1/update/install", post(receive))
}

fn header_b64(h: &HeaderMap, name: &str) -> AppResult<Vec<u8>> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let v = h
        .get(name)
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| AppError::bad_request(format!("missing {name}")))?;
    STANDARD
        .decode(v)
        .map_err(|_| AppError::bad_request(format!("{name} is not base64")))
}

/// `POST /api/v1/update/install`: body is the release archive for this machine; headers carry
/// the version, `SHA256SUMS` and its signature (base64). Answers once installed, then restarts.
async fn receive(State(state): State<AppState>, headers: HeaderMap, body: Body) -> AppResult<Json<Value>> {
    if let Some((_, why)) = install::blocker(state.cfg.update.allow_remote) {
        return Err(AppError::forbidden(format!("this machine can't update itself: {why}")));
    }
    if state.cfg.panel.enabled {
        return Err(AppError::bad_request("update the hub through the Nexus update page"));
    }
    if install::update_pending(&state.cfg.data_dir) {
        return Err(AppError::new(StatusCode::CONFLICT, "an update is still pending"));
    }
    let key = state.selfupdate.key.clone().ok_or_else(|| {
        AppError::forbidden("this build has no update key, so it cannot check that a release is genuine")
    })?;
    let version = headers
        .get("x-nexus-version")
        .and_then(|v| v.to_str().ok())
        .and_then(verify::parse_version)
        .ok_or_else(|| AppError::bad_request("missing x-nexus-version"))?;
    if !verify::is_newer(&version, VERSION) {
        return Err(AppError::bad_request(format!(
            "{version} is not newer than {VERSION}; going back is not allowed"
        )));
    }
    let sums = header_b64(&headers, "x-nexus-sums")?;
    let sig = String::from_utf8(header_b64(&headers, "x-nexus-signature")?)
        .map_err(|_| AppError::bad_request("bad signature"))?;
    verify::verify_sums(&key, &sums, &sig, &version).map_err(AppError::forbidden)?;
    let arch = install::release_arch().unwrap_or_default();
    let file = format!("nexus-linux-{arch}.tar.gz");
    let expected = verify::sum_for(&String::from_utf8_lossy(&sums), &file)
        .ok_or_else(|| AppError::bad_request(format!("the release has no build for {arch}")))?;

    let Ok(_busy) = state.selfupdate.busy.clone().try_lock_owned() else {
        return Err(AppError::new(
            StatusCode::CONFLICT,
            "an update is already being installed",
        ));
    };
    let dir = install::work_dir(&state.cfg.data_dir);
    tokio::fs::create_dir_all(&dir).await.map_err(anyhow::Error::from)?;
    let path = dir.join(&file);
    save_checked(body.into_data_stream(), &path, &expected)
        .await
        .map_err(AppError::bad_request)?;

    let version = version.to_string();
    let target_state = state.clone();
    let p = path.clone();
    let v = version.clone();
    tokio::task::spawn_blocking(move || {
        install::install(
            &p,
            &v,
            &install::Target {
                config: &target_state.selfupdate.config_path,
                data_dir: &target_state.cfg.data_dir,
                panel_dir: None,
                distribution: None,
            },
        )
    })
    .await
    .map_err(|e| anyhow::anyhow!(e))?
    .map_err(|e| AppError::new(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")))?;
    let _ = tokio::fs::remove_file(&path).await;

    schedule_restart(&state);
    Ok(Json(json!({ "ok": true, "version": version })))
}

/// Restarts a moment later, after the answer has gone out. Signed-in people stay signed in.
fn schedule_restart(state: &AppState) {
    let state = state.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(800)).await;
        if state.cfg.panel.enabled {
            state.sessions.handover(&state.cfg.data_dir);
        }
        install::restart();
    });
}

/// Streams a download to `path`, refusing anything too large or with the wrong checksum.
async fn save_checked<S, E>(mut stream: S, path: &Path, expected: &[u8; 32]) -> Result<(), String>
where
    S: futures_util::Stream<Item = Result<bytes::Bytes, E>> + Unpin,
    E: std::fmt::Display,
{
    let tmp = path.with_extension("part");
    let mut f = tokio::fs::File::create(&tmp).await.map_err(|e| e.to_string())?;
    let mut hash = Sha256::new();
    let mut size = 0u64;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| format!("transfer failed: {e}"))?;
        size += chunk.len() as u64;
        if size > install::MAX_ARCHIVE {
            let _ = tokio::fs::remove_file(&tmp).await;
            return Err("the archive is larger than expected".into());
        }
        hash.update(&chunk);
        f.write_all(&chunk).await.map_err(|e| e.to_string())?;
    }
    f.flush().await.map_err(|e| e.to_string())?;
    drop(f);
    if hash.finalize().as_slice() != expected {
        let _ = tokio::fs::remove_file(&tmp).await;
        return Err("the archive's checksum does not match the signed list".into());
    }
    tokio::fs::rename(&tmp, path).await.map_err(|e| e.to_string())?;
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Hub: status, check, roll out

pub fn hub_routes() -> Router<AppState> {
    Router::new()
        .route("/api/update", get(status))
        .route("/api/plugin-catalog", get(catalog::get))
        .route("/api/update/check", post(check))
        .route("/api/update/apply", post(apply))
        .route("/api/update/holds/{id}", put(set_hold))
}

#[derive(Serialize)]
struct MachineView {
    id: String,
    name: String,
    local: bool,
    version: Option<String>,
    arch: Option<String>,
    can_install: bool,
    blocker: Option<String>,
    error: Option<String>,
    on_hold: bool,
}

async fn machine_info(state: &AppState, node: Option<&Node>) -> MachineView {
    let (id, name, local) = match node {
        Some(n) => (n.id.clone(), n.name.clone(), false),
        None => (LOCAL.to_owned(), state.cfg.display_name(), true),
    };
    let mut view = MachineView {
        id,
        name,
        local,
        version: None,
        arch: None,
        can_install: false,
        blocker: None,
        error: None,
        on_hold: false,
    };
    let info = match node {
        None => Ok(json!({ "version": VERSION, "update": info_json(state) })),
        Some(n) => node_info(state, n).await,
    };
    match info {
        Ok(v) => {
            view.version = v["version"].as_str().map(str::to_owned);
            let u = &v["update"];
            if u.is_object() {
                view.arch = u["arch"].as_str().map(str::to_owned);
                view.can_install = u["can_install"].as_bool().unwrap_or(false);
                view.blocker = u["blocker"].as_str().map(str::to_owned);
            } else {
                view.blocker = Some("old".into());
            }
        }
        Err(e) => view.error = Some(e),
    }
    view
}

async fn node_info(state: &AppState, n: &Node) -> Result<Value, String> {
    let res = state
        .http
        .get(format!("{}/api/v1/info", n.url))
        .bearer_auth(&n.token)
        .timeout(Duration::from_secs(5))
        .send()
        .await
        .map_err(|e| format!("unreachable: {e}"))?;
    if !res.status().is_success() {
        return Err(format!("answered {}", res.status()));
    }
    res.json().await.map_err(|e| e.to_string())
}

async fn machines(state: &AppState) -> Vec<MachineView> {
    let nodes = state.registry.all().await;
    let mut out = vec![machine_info(state, None).await];
    let remote = futures_util::future::join_all(nodes.iter().map(|n| machine_info(state, Some(n)))).await;
    out.extend(remote);
    out
}

async fn status_json(state: &AppState) -> Value {
    let check = state.selfupdate.check.read().await.clone();
    let newer = check
        .latest
        .as_ref()
        .is_some_and(|l| semver::Version::parse(&l.version).is_ok_and(|v| verify::is_newer(&v, VERSION)));
    let mut machines = machines(state).await;
    let holds_unavailable = match &*state.selfupdate.holds.read().await {
        Holds::Ready(ids) => {
            for machine in &mut machines {
                machine.on_hold = ids.contains(&machine.id);
            }
            false
        }
        Holds::Unavailable => true,
    };
    let building = newer && check.latest.as_ref().is_some_and(|l| l.building);
    json!({
        "current": VERSION,
        "latest": check.latest,
        "available": newer && !building,
        "building": building,
        "checked": check.checked,
        "error": check.error,
        "auto_check": state.cfg.update.check,
        "verifies": state.selfupdate.key.as_ref().map(PublicKey::id),
        "machines": machines,
        "holds_unavailable": holds_unavailable,
        "rollout": *state.selfupdate.rollout.read().await,
    })
}

/// `GET /api/update`
async fn status(State(state): State<AppState>) -> Json<Value> {
    Json(status_json(&state).await)
}

/// `POST /api/update/check`: look now.
async fn check(State(state): State<AppState>) -> Json<Value> {
    check_now(&state).await;
    Json(status_json(&state).await)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HoldBody {
    hold: bool,
}

/// Require a browser administrator session rather than accepting a machine token.
async fn set_hold(
    State(state): State<AppState>,
    Extension(who): Extension<Principal>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<HoldBody>,
) -> AppResult<Json<Value>> {
    if !matches!(who, Principal::User(u) if u.role == Role::Admin) {
        return Err(AppError::forbidden("an administrator session is required"));
    }
    if !holds::valid_id(&id) || (id != LOCAL && state.registry.get(&id).await.is_none()) {
        return Err(AppError::not_found("no such machine"));
    }
    // The rollout holds this same lock from target selection through its last dispatch.
    // The pending marker also covers the short interval before the hub restarts.
    let Ok(_busy) = state.selfupdate.busy.clone().try_lock_owned() else {
        return Err(AppError::new(StatusCode::CONFLICT, "updates are in progress"));
    };
    if install::update_pending(&state.cfg.data_dir) {
        return Err(AppError::new(StatusCode::CONFLICT, "an update is still pending"));
    }
    state
        .selfupdate
        .holds
        .write()
        .await
        .set(&state.cfg.data_dir, &id, body.hold)?;
    Ok(Json(json!({ "id": id, "on_hold": body.hold })))
}

#[derive(Deserialize)]
struct ApplyBody {
    /// Machines to update; all that are behind when not given.
    #[serde(default)]
    nodes: Option<Vec<String>>,
    /// Optional version from the panel's frozen review.
    #[serde(default)]
    version: Option<String>,
}

fn rollout_targets(
    views: Vec<MachineView>,
    selected: Option<&[String]>,
    held: &BTreeSet<String>,
    version: &semver::Version,
) -> (Vec<MachineView>, Vec<SkippedNode>) {
    let (targets, held): (Vec<_>, Vec<_>) = views
        .into_iter()
        .filter(|m| selected.is_none_or(|ids| ids.contains(&m.id)))
        .filter(|m| m.can_install && m.version.as_deref().is_some_and(|v| verify::is_newer(version, v)))
        .partition(|m| !held.contains(&m.id));
    let held = held
        .into_iter()
        .map(|m| SkippedNode { id: m.id, name: m.name })
        .collect();
    (targets, held)
}

/// `POST /api/update/apply`: install the latest release on the chosen machines, the hub last.
async fn apply(State(state): State<AppState>, Json(body): Json<ApplyBody>) -> AppResult<Json<Value>> {
    if state.selfupdate.key.is_none() {
        return Err(AppError::forbidden(
            "this hub has no update key, so it cannot check that a release is genuine",
        ));
    }
    // The last check may have seen the release before its files were uploaded: look again.
    if state
        .selfupdate
        .check
        .read()
        .await
        .latest
        .as_ref()
        .is_none_or(|l| l.building)
    {
        check_now(&state).await;
    }
    let release = state
        .selfupdate
        .check
        .read()
        .await
        .latest
        .clone()
        .ok_or_else(|| AppError::bad_request("look for an update first"))?;
    if release.building {
        return Err(AppError::bad_request(format!(
            "Nexus {} is still being built; try again in a few minutes",
            release.version
        )));
    }
    if body
        .version
        .as_deref()
        .is_some_and(|expected| expected != release.version)
    {
        return Err(AppError::new(
            StatusCode::CONFLICT,
            "the release changed; review the update again",
        ));
    }
    let version = semver::Version::parse(&release.version).map_err(|_| AppError::bad_request("bad release version"))?;
    let Ok(guard) = state.selfupdate.busy.clone().try_lock_owned() else {
        return Err(AppError::new(StatusCode::CONFLICT, "an update is already running"));
    };

    if install::update_pending(&state.cfg.data_dir) {
        return Err(AppError::new(StatusCode::CONFLICT, "an update is still pending"));
    }

    let nodes = state.registry.all().await;
    let views = machines(&state).await;
    let (targets, held) = match &*state.selfupdate.holds.read().await {
        Holds::Ready(holds) => rollout_targets(views, body.nodes.as_deref(), holds, &version),
        Holds::Unavailable => return Err(AppError::unavailable("update hold settings could not be loaded")),
    };
    if targets.is_empty() {
        return Err(AppError::bad_request(if held.is_empty() {
            "no machine needs or can take this update"
        } else {
            "all eligible selected machines have an update hold"
        }));
    }
    let rollout = Rollout {
        version: release.version.clone(),
        started: now(),
        finished: None,
        held,
        // Remote machines first, the hub last: it restarts when done.
        nodes: {
            let mut v: Vec<NodeProgress> = targets
                .iter()
                .map(|m| NodeProgress {
                    id: m.id.clone(),
                    name: m.name.clone(),
                    step: Step::Waiting,
                    message: String::new(),
                })
                .collect();
            v.sort_by_key(|n| n.id == LOCAL);
            v
        },
    };
    *state.selfupdate.rollout.write().await = Some(rollout.clone());
    let _ = save_rollout(&state.cfg.data_dir, &rollout);

    let arches: std::collections::HashMap<String, String> = targets
        .iter()
        .filter_map(|m| Some((m.id.clone(), m.arch.clone()?)))
        .collect();
    let st = state.clone();
    tokio::spawn(async move {
        let _guard = guard;
        run_rollout(&st, &release, &version, &nodes, &arches).await;
    });
    Ok(Json(
        json!({ "ok": true, "version": rollout.version, "held": rollout.held }),
    ))
}

async fn set_step(state: &AppState, id: &str, step: Step, message: impl Into<String>) {
    let mut guard = state.selfupdate.rollout.write().await;
    let Some(r) = guard.as_mut() else { return };
    if let Some(n) = r.nodes.iter_mut().find(|n| n.id == id) {
        n.step = step;
        n.message = message.into();
    }
    let _ = save_rollout(&state.cfg.data_dir, r);
}

async fn finish(state: &AppState) {
    let mut guard = state.selfupdate.rollout.write().await;
    if let Some(r) = guard.as_mut() {
        r.finished = Some(now());
        let _ = save_rollout(&state.cfg.data_dir, r);
    }
}

struct Signed {
    sums: Vec<u8>,
    sig: String,
}

async fn download_small(state: &AppState, release: &Release, name: &str, max: usize) -> Result<Vec<u8>, String> {
    let asset = release
        .asset(name)
        .ok_or_else(|| format!("the release has no {name}; it can't be checked, so it won't be installed"))?;
    let res = state
        .http
        .get(&asset.url)
        .header("User-Agent", format!("nexus/{VERSION}"))
        .send()
        .await
        .map_err(|e| format!("downloading {name}: {e}"))?;
    if !res.status().is_success() {
        return Err(format!("downloading {name}: {}", res.status()));
    }
    limited_bytes(res, max).await
}

/// Downloads `file` from the release into the cache, unless a checked copy is there.
async fn fetch_archive(state: &AppState, release: &Release, signed: &Signed, file: &str) -> Result<PathBuf, String> {
    let expected = verify::sum_for(&String::from_utf8_lossy(&signed.sums), file)
        .ok_or_else(|| format!("the release has no {file}"))?;
    let dir = install::work_dir(&state.cfg.data_dir)
        .join("cache")
        .join(&release.version);
    tokio::fs::create_dir_all(&dir).await.map_err(|e| e.to_string())?;
    let path = dir.join(file);
    if let Ok(bytes) = tokio::fs::read(&path).await
        && Sha256::digest(&bytes).as_slice() == expected
    {
        return Ok(path);
    }
    let asset = release
        .asset(file)
        .ok_or_else(|| format!("the release has no {file}"))?;
    if asset.size > install::MAX_ARCHIVE {
        return Err(format!("{file} is larger than expected"));
    }
    let res = state
        .http
        .get(&asset.url)
        .header("User-Agent", format!("nexus/{VERSION}"))
        .timeout(Duration::from_secs(1800))
        .send()
        .await
        .map_err(|e| format!("downloading {file}: {e}"))?;
    if !res.status().is_success() {
        return Err(format!("downloading {file}: {}", res.status()));
    }
    save_checked(res.bytes_stream(), &path, &expected).await?;
    Ok(path)
}

async fn run_rollout(
    state: &AppState,
    release: &Release,
    version: &semver::Version,
    nodes: &[Node],
    arches: &std::collections::HashMap<String, String>,
) {
    let order: Vec<String> = state
        .selfupdate
        .rollout
        .read()
        .await
        .as_ref()
        .map(|r| r.nodes.iter().map(|n| n.id.clone()).collect())
        .unwrap_or_default();
    let fail_all = |msg: String| {
        let order = order.clone();
        async move {
            for id in &order {
                set_step(state, id, Step::Failed, msg.clone()).await;
            }
            finish(state).await;
        }
    };

    // The hub checks the signature first; each machine checks it again itself.
    let signed = match async {
        let sums = download_small(state, release, SUMS, 64 * 1024).await?;
        let sig = download_small(state, release, SIG, 4096).await?;
        let sig = String::from_utf8(sig).map_err(|_| "the signature is not text".to_string())?;
        let key = state.selfupdate.key.as_ref().ok_or("no update key")?;
        verify::verify_sums(key, &sums, &sig, version)?;
        Ok::<_, String>(Signed { sums, sig })
    }
    .await
    {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!("update {version} refused: {e}");
            return fail_all(e).await;
        }
    };

    let mut local = false;
    for id in &order {
        if id == LOCAL {
            local = true;
            continue;
        }
        let Some(node) = nodes.iter().find(|n| &n.id == id) else {
            set_step(state, id, Step::Failed, "no longer connected").await;
            continue;
        };
        set_step(state, id, Step::Installing, "").await;
        match update_node(state, release, &signed, node, arches.get(id)).await {
            Ok(()) => set_step(state, id, Step::Done, "").await,
            Err(e) => {
                tracing::warn!(node = %id, "update failed: {e}");
                set_step(state, id, Step::Failed, e).await;
            }
        }
    }

    if !local {
        return finish(state).await;
    }
    set_step(state, LOCAL, Step::Installing, "").await;
    let result = async {
        let arch = install::release_arch().ok_or("no build for this CPU type")?;
        let path = fetch_archive(state, release, &signed, &format!("nexus-linux-{arch}.tar.gz")).await?;
        let dist = if state.cfg.panel.enabled {
            Some(prepare_dist(state, release, &signed, arch).await?)
        } else {
            None
        };
        let st = state.clone();
        let v = release.version.clone();
        tokio::task::spawn_blocking(move || {
            let result = install::install(
                &path,
                &v,
                &install::Target {
                    config: &st.selfupdate.config_path,
                    data_dir: &st.cfg.data_dir,
                    panel_dir: st.cfg.panel.enabled.then_some(st.cfg.panel.dir.as_path()),
                    distribution: dist.as_deref().map(|d| (d, st.cfg.panel.dist_dir.as_path())),
                },
            );
            if let Some(dir) = dist {
                let _ = std::fs::remove_dir_all(dir);
            }
            result
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("{e:#}"))
    }
    .await;
    match result {
        Ok(()) => {
            // Closed by finish_after_restart once the new version is up.
            set_step(state, LOCAL, Step::Restarting, "").await;
            schedule_restart(state);
        }
        Err(e) => {
            tracing::warn!("updating the hub failed: {e}");
            set_step(state, LOCAL, Step::Failed, e).await;
            finish(state).await;
        }
    }
}

async fn update_node(
    state: &AppState,
    release: &Release,
    signed: &Signed,
    node: &Node,
    arch: Option<&String>,
) -> Result<(), String> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let arch = arch.ok_or("no build for its CPU type")?;
    let path = fetch_archive(state, release, signed, &format!("nexus-linux-{arch}.tar.gz")).await?;
    let file = tokio::fs::File::open(&path).await.map_err(|e| e.to_string())?;
    let body = reqwest::Body::wrap_stream(tokio_util::io::ReaderStream::new(file));
    let res = state
        .http
        .post(format!("{}/api/v1/update/install", node.url))
        .bearer_auth(&node.token)
        .header("x-nexus-version", &release.version)
        .header("x-nexus-sums", STANDARD.encode(&signed.sums))
        .header("x-nexus-signature", STANDARD.encode(&signed.sig))
        .header("content-type", "application/gzip")
        .body(body)
        .timeout(Duration::from_secs(900))
        .send()
        .await
        .map_err(|e| format!("could not send the update: {e}"))?;
    if res.status() == StatusCode::NOT_FOUND {
        return Err("runs a Nexus too old to update itself: run `sudo nexusctl update` there once".into());
    }
    if !res.status().is_success() {
        let status = res.status();
        let msg = res
            .json::<Value>()
            .await
            .ok()
            .and_then(|v| v["error"].as_str().map(str::to_owned))
            .unwrap_or_else(|| format!("answered {status}"));
        return Err(msg);
    }
    set_step(state, &node.id, Step::Restarting, "").await;

    // Wait until it answers with the new version.
    let deadline = tokio::time::Instant::now() + COME_BACK;
    tokio::time::sleep(Duration::from_secs(2)).await;
    loop {
        if let Ok(v) = node_info(state, node).await
            && v["version"].as_str() == Some(release.version.as_str())
        {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "did not come back as {} within {} minutes; it rolls itself back if the new version keeps failing",
                release.version,
                COME_BACK.as_secs() / 60
            ));
        }
        tokio::time::sleep(Duration::from_secs(3)).await;
    }
}

/// Prepare the full hub distribution without touching the HTTP download directory.
async fn prepare_dist(state: &AppState, release: &Release, signed: &Signed, arch: &str) -> Result<PathBuf, String> {
    let own = format!("nexus-linux-{arch}.tar.gz");
    let mut names = vec![own.clone()];
    match tokio::fs::read_dir(&state.cfg.panel.dist_dir).await {
        Ok(mut entries) => {
            while let Some(entry) = entries.next_entry().await.map_err(|e| e.to_string())? {
                let name = entry
                    .file_name()
                    .into_string()
                    .map_err(|_| "unexpected distribution entry")?;
                let kind = entry.file_type().await.map_err(|e| e.to_string())?;
                if !kind.is_file() {
                    return Err(format!("unexpected distribution entry: {name}"));
                }
                match name.as_str() {
                    "nexus-linux-amd64.tar.gz"
                    | "nexus-linux-arm64.tar.gz"
                    | "nexus-linux-armv7.tar.gz"
                    | "nexus-src.tar.gz"
                        if name != own =>
                    {
                        names.push(name)
                    }
                    "install.sh" | SUMS | SIG => {}
                    _ if name == own => {}
                    _ => return Err(format!("unexpected distribution entry: {name}")),
                }
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.to_string()),
    }

    let dir = install::work_dir(&state.cfg.data_dir).join("dist-staging");
    match tokio::fs::remove_dir_all(&dir).await {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.to_string()),
    }
    tokio::fs::create_dir_all(&dir).await.map_err(|e| e.to_string())?;
    for name in names {
        let path = fetch_archive(state, release, signed, &name).await?;
        tokio::fs::copy(&path, dir.join(&name))
            .await
            .map_err(|e| e.to_string())?;
        if name == own {
            let dest = dir.clone();
            tokio::task::spawn_blocking(move || extract_installer(&path, &dest))
                .await
                .map_err(|e| e.to_string())?
                .map_err(|e| format!("{e:#}"))?;
        }
    }
    tokio::fs::write(dir.join(SUMS), &signed.sums)
        .await
        .map_err(|e| e.to_string())?;
    tokio::fs::write(dir.join(SIG), &signed.sig)
        .await
        .map_err(|e| e.to_string())?;
    Ok(dir)
}

/// Copies `nexus/install.sh` out of a checked archive into the hub's download folder.
fn extract_installer(archive: &Path, dist: &Path) -> anyhow::Result<()> {
    use std::io::Read;
    let f = std::fs::File::open(archive)?;
    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(f));
    for entry in tar.entries()? {
        let mut entry = entry?;
        if entry.path()?.as_os_str() == "nexus/install.sh" && entry.header().entry_type().is_file() {
            let mut buf = Vec::new();
            anyhow::ensure!(entry.size() <= 1024 * 1024, "release installer is too large");
            entry.read_to_end(&mut buf)?;
            let tmp = dist.join("install.sh.new");
            std::fs::write(&tmp, &buf)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))?;
            }
            std::fs::rename(&tmp, dist.join("install.sh"))?;
            return Ok(());
        }
    }
    anyhow::bail!("the release archive has no installer")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rollout_never_adds_held_machines_or_machines_outside_the_review() {
        let view = |id: &str, installed: &str, ok| MachineView {
            id: id.into(),
            name: id.into(),
            local: id == LOCAL,
            version: Some(installed.into()),
            arch: Some("amd64".into()),
            can_install: ok,
            blocker: None,
            error: None,
            // The server uses the saved hold set, not any view or client flag.
            on_hold: false,
        };
        let version = semver::Version::new(2, 0, 0);
        let all = || {
            vec![
                view(LOCAL, "1.0.0", true),
                view("pi", "1.0.0", true),
                view("pi-2", "1.0.0", true),
                view("old", "1.0.0", false),
                view("current", "2.0.0", true),
            ]
        };
        let held = BTreeSet::from(["pi".into(), "old".into(), "current".into()]);
        let (targets, skipped) = rollout_targets(all(), None, &held, &version);
        assert_eq!(
            targets.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
            [LOCAL, "pi-2"]
        );
        assert_eq!(skipped.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["pi"]);
        let (targets, skipped) = rollout_targets(all(), Some(&["pi".into()]), &held, &version);
        assert!(targets.is_empty());
        assert_eq!(skipped[0].id, "pi");
        // Clearing the hold cannot silently expand a frozen review.
        let (targets, skipped) = rollout_targets(all(), Some(&["pi-2".into()]), &BTreeSet::new(), &version);
        assert_eq!(targets.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["pi-2"]);
        assert!(skipped.is_empty());
    }

    #[test]
    fn old_rollout_documents_load_and_skips_stay_separate() {
        let legacy = json!({
            "version": VERSION,
            "started": 1,
            "finished": null,
            "nodes": [{"id": LOCAL, "name": "Hub", "step": "restarting", "message": ""}]
        });
        let mut r = serde_json::from_value::<Rollout>(legacy).unwrap();
        assert!(r.held.is_empty());
        r.held.push(SkippedNode {
            id: "nas".into(),
            name: "NAS".into(),
        });
        let r = finish_after_restart(r);
        assert_eq!(r.nodes[0].step, Step::Done);
        assert_eq!(r.held[0].id, "nas");
        let value = serde_json::to_value(r).unwrap();
        assert_eq!(value["nodes"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn closes_an_interrupted_rollout() {
        let r = Rollout {
            version: VERSION.into(),
            started: 1,
            finished: None,
            held: Vec::new(),
            nodes: vec![
                NodeProgress {
                    id: "pi".into(),
                    name: "Pi".into(),
                    step: Step::Done,
                    message: String::new(),
                },
                NodeProgress {
                    id: "nas".into(),
                    name: "NAS".into(),
                    step: Step::Installing,
                    message: String::new(),
                },
                NodeProgress {
                    id: LOCAL.into(),
                    name: "Hub".into(),
                    step: Step::Restarting,
                    message: String::new(),
                },
            ],
        };
        let r = finish_after_restart(r);
        assert!(r.finished.is_some());
        assert_eq!(r.nodes[0].step, Step::Done);
        assert_eq!(r.nodes[1].step, Step::Failed);
        assert_eq!(r.nodes[2].step, Step::Done);

        let r = Rollout {
            version: "99.0.0".into(),
            started: 1,
            finished: None,
            held: Vec::new(),
            nodes: vec![NodeProgress {
                id: LOCAL.into(),
                name: "Hub".into(),
                step: Step::Restarting,
                message: String::new(),
            }],
        };
        assert_eq!(finish_after_restart(r).nodes[0].step, Step::Failed);
    }

    #[test]
    fn default_config_is_valid() {
        UpdateConfig::default().validate().unwrap();
        let bad = UpdateConfig {
            public_key: Some("nope".into()),
            ..Default::default()
        };
        assert!(bad.validate().is_err());
    }
}
