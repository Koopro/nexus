//! Home Assistant: finds instances on this machine (Docker container or Supervised install) and
//! on the network, and shows their status, version, updates, backups, logs and entities, with
//! restart and update actions.
//!
//! Without a token Nexus only knows what Docker and Home Assistant's public pages say: running
//! or not, the installed version (image label) and the newest release. With a long-lived access
//! token it uses Home Assistant's own API, which works the same for Container, Supervised and
//! Home Assistant OS.
//!
//! Tokens live in `data_dir/homeassistant.json` (mode 0600) and never go back to the browser.
//! A token is only ever sent to the address it was saved with: changing the address drops it,
//! so a stolen panel session can't point Nexus at another host to collect the token.

use std::{
    collections::HashMap,
    path::PathBuf,
    time::{Duration, Instant},
};

use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use bollard::query_parameters::{ListContainersOptions, LogsOptions, RestartContainerOptions};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::{Mutex, RwLock};
use tokio_tungstenite::tungstenite::Message;

use crate::{
    AppState,
    error::{AppError, AppResult},
};

const HA_PORT: u16 = 8123;
/// Home Assistant's own release feed; the same one its update entities use.
const VERSION_FEED: &str = "https://version.home-assistant.io/stable.json";
const LATEST_TTL: Duration = Duration::from_secs(6 * 3600);
/// How long the status probe of the overview may take per instance.
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_LOG_BYTES: usize = 2 * 1024 * 1024;

// ---------------------------------------------------------------------------------------------
// Storage

/// An instance the user connected or named. Instances found on this machine appear without
/// being saved; saving one only adds a name and a token.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Saved {
    id: String,
    name: String,
    url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    token: Option<String>,
    /// Name of the local Docker container, for instances that run on this machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    container: Option<String>,
}

pub struct Store {
    path: PathBuf,
    saved: RwLock<Vec<Saved>>,
    /// Newest stable version and when it was fetched.
    latest: Mutex<Option<(Instant, Option<String>)>>,
    /// Talks to Home Assistant. No redirects, so the token never follows one to another host.
    http: reqwest::Client,
}

impl Store {
    pub fn load(data_dir: &std::path::Path) -> anyhow::Result<Self> {
        let path = data_dir.join("homeassistant.json");
        let saved = match std::fs::read_to_string(&path) {
            Ok(s) => serde_json::from_str(&s)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e.into()),
        };
        Ok(Self {
            path,
            saved: RwLock::new(saved),
            latest: Mutex::new(None),
            http: crate::http_client(|| {
                reqwest::Client::builder()
                    .connect_timeout(Duration::from_secs(4))
                    .timeout(Duration::from_secs(20))
                    .redirect(reqwest::redirect::Policy::none())
            })?,
        })
    }

    async fn save(&self, list: &[Saved]) -> anyhow::Result<()> {
        if let Some(dir) = self.path.parent() {
            tokio::fs::create_dir_all(dir).await?;
        }
        let tmp = self.path.with_extension("json.tmp");
        let bytes = serde_json::to_vec_pretty(list)?;
        // Created private, so the token is never readable by others, not even for a moment.
        let mut opts = tokio::fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        opts.mode(0o600);
        {
            use tokio::io::AsyncWriteExt;
            let mut f = opts.open(&tmp).await?;
            f.write_all(&bytes).await?;
            f.sync_all().await?;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            tokio::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600)).await?;
        }
        tokio::fs::rename(&tmp, &self.path).await?;
        Ok(())
    }

    /// Newest stable Home Assistant release, cached for a few hours. `None` when offline.
    async fn latest_version(&self) -> Option<String> {
        let mut cached = self.latest.lock().await;
        if let Some((at, v)) = cached.as_ref()
            && at.elapsed() < LATEST_TTL
        {
            return v.clone();
        }
        let v = async {
            let feed: Value = self
                .http
                .get(VERSION_FEED)
                .timeout(PROBE_TIMEOUT)
                .send()
                .await
                .ok()?
                .error_for_status()
                .ok()?
                .json()
                .await
                .ok()?;
            feed.pointer("/homeassistant/default")
                .and_then(Value::as_str)
                .map(str::to_string)
        }
        .await;
        // A failed fetch is retried after ten minutes, not six hours.
        let at = if v.is_some() {
            Instant::now()
        } else {
            Instant::now()
                .checked_sub(LATEST_TTL - Duration::from_secs(600))
                .unwrap_or_else(Instant::now)
        };
        *cached = Some((at, v.clone()));
        v
    }
}

fn enabled(state: &AppState) -> AppResult<()> {
    if state.cfg.features.homeassistant {
        Ok(())
    } else {
        Err(AppError::forbidden(
            "Home Assistant support is turned off on this machine (features.homeassistant)",
        ))
    }
}

// ---------------------------------------------------------------------------------------------
// Detection

/// A Home Assistant container on this machine.
#[derive(Debug, Clone, Serialize)]
struct LocalHa {
    id: String,
    name: String,
    image: String,
    state: String,
    running: bool,
    /// Installed version from the image label.
    version: Option<String>,
    /// Managed by the Supervisor (a `hassio_supervisor` container runs next to it).
    supervised: bool,
    /// Host port Home Assistant answers on.
    port: u16,
}

/// Official, Supervisor and common community images of Home Assistant Core.
fn is_ha_image(image: &str, labels: &HashMap<String, String>) -> bool {
    if labels.get("io.hass.type").is_some_and(|t| t == "core") {
        return true;
    }
    // ghcr.io/home-assistant/home-assistant:stable → home-assistant/home-assistant
    let no_tag = image.split('@').next().unwrap_or(image);
    let no_tag = match no_tag.rsplit_once(':') {
        Some((repo, tag)) if !tag.contains('/') => repo,
        _ => no_tag,
    };
    let repo = no_tag.to_ascii_lowercase();
    let last = repo.rsplit('/').next().unwrap_or(&repo);
    last == "home-assistant"
        || last == "homeassistant"
        // Supervised and HAOS machine images: qemux86-64-homeassistant, raspberrypi4-64-homeassistant.
        || last.ends_with("-homeassistant")
}

fn version_from(image: &str, labels: &HashMap<String, String>) -> Option<String> {
    labels
        .get("io.hass.version")
        .or_else(|| labels.get("org.opencontainers.image.version"))
        .cloned()
        .or_else(|| {
            let tag = image.rsplit_once(':')?.1;
            tag.starts_with(|c: char| c.is_ascii_digit()).then(|| tag.to_string())
        })
}

async fn detect_local(state: &AppState) -> Vec<LocalHa> {
    let Some(d) = state.docker.as_ref().filter(|_| state.cfg.features.docker) else {
        return Vec::new();
    };
    let opts = ListContainersOptions {
        all: true,
        ..Default::default()
    };
    let Ok(list) = d.list_containers(Some(opts)).await else {
        return Vec::new();
    };
    let name_of = |names: &Option<Vec<String>>| {
        names
            .as_ref()
            .and_then(|n| n.first())
            .map(|n| n.trim_start_matches('/').to_string())
            .unwrap_or_default()
    };
    let supervised = list.iter().any(|c| name_of(&c.names) == "hassio_supervisor");
    list.iter()
        .filter_map(|c| {
            let name = name_of(&c.names);
            let image = c.image.clone().unwrap_or_default();
            let labels = c.labels.clone().unwrap_or_default();
            if name.starts_with("hassio_") || name.starts_with("addon_") || !is_ha_image(&image, &labels) {
                return None;
            }
            let state_s = c.state.map(|s| s.to_string()).unwrap_or_default();
            // Home Assistant normally runs with host networking; otherwise use the published port.
            let port = c
                .ports
                .iter()
                .flatten()
                .find(|p| p.private_port == HA_PORT)
                .and_then(|p| p.public_port)
                .unwrap_or(HA_PORT);
            Some(LocalHa {
                id: c.id.clone().unwrap_or_default(),
                running: state_s == "running",
                version: version_from(&image, &labels),
                state: state_s,
                supervised: supervised && name == "homeassistant",
                name,
                image,
                port,
            })
        })
        .collect()
}

/// Devices on the network map that look like Home Assistant.
async fn detect_network(state: &AppState) -> Vec<Found> {
    state
        .discovery
        .devices()
        .await
        .into_iter()
        .filter(|d| d.online || d.ports.contains(&HA_PORT))
        .filter(|d| d.ports.contains(&HA_PORT) || d.services.iter().any(|s| s == "home-assistant"))
        .map(|d| Found {
            name: d
                .name
                .clone()
                .or_else(|| d.hostname.clone())
                .unwrap_or_else(|| "Home Assistant".into()),
            url: format!("http://{}:{HA_PORT}", d.ip),
            is_self: d.is_self,
        })
        .collect()
}

#[derive(Debug, Clone, Serialize)]
struct Found {
    name: String,
    url: String,
    #[serde(skip)]
    is_self: bool,
}

// ---------------------------------------------------------------------------------------------
// Instances

#[derive(Debug, Clone)]
struct Instance {
    id: String,
    name: String,
    url: String,
    token: Option<String>,
    saved: bool,
    local: Option<LocalHa>,
}

fn local_id(container: &str) -> String {
    format!("local-{}", slug(container))
}

fn slug(s: &str) -> String {
    let s: String = s
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let s = s.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-");
    if s.is_empty() { "home-assistant".into() } else { s }
}

/// Saved instances, plus Home Assistant containers on this machine that aren't saved yet.
async fn instances(state: &AppState) -> Vec<Instance> {
    let local = detect_local(state).await;
    let saved = state.homeassistant.saved.read().await.clone();
    let mut out: Vec<Instance> = saved
        .iter()
        .map(|s| Instance {
            id: s.id.clone(),
            name: s.name.clone(),
            url: s.url.clone(),
            token: s.token.clone(),
            saved: true,
            local: s
                .container
                .as_ref()
                .and_then(|c| local.iter().find(|l| &l.name == c).cloned()),
        })
        .collect();
    for l in local {
        if saved.iter().any(|s| s.container.as_deref() == Some(l.name.as_str())) {
            continue;
        }
        out.push(Instance {
            id: local_id(&l.name),
            name: "Home Assistant".into(),
            url: format!("http://127.0.0.1:{}", l.port),
            token: None,
            saved: false,
            local: Some(l),
        });
    }
    out
}

async fn instance(state: &AppState, id: &str) -> AppResult<Instance> {
    instances(state)
        .await
        .into_iter()
        .find(|i| i.id == id)
        .ok_or_else(|| AppError::not_found("no such Home Assistant"))
}

fn need_token(i: &Instance) -> AppResult<&str> {
    i.token
        .as_deref()
        .ok_or_else(|| AppError::new(StatusCode::CONFLICT, "Add a long-lived access token to use this"))
}

// ---------------------------------------------------------------------------------------------
// Home Assistant API client

struct Ha<'a> {
    http: &'a reqwest::Client,
    base: &'a str,
    token: &'a str,
}

fn ha_status_error(status: reqwest::StatusCode, body: &str) -> AppError {
    let msg = match status.as_u16() {
        401 => "Home Assistant rejected the access token".to_string(),
        403 => "This needs a token from an administrator account".to_string(),
        404 => "Home Assistant doesn't offer this (too old, or not available on this install type)".to_string(),
        _ => {
            let text: String = body.chars().take(200).collect();
            format!("Home Assistant answered {status}: {}", text.trim())
        }
    };
    AppError::new(StatusCode::BAD_GATEWAY, msg)
}

fn ha_net_error(e: reqwest::Error) -> AppError {
    let msg = if e.is_timeout() {
        "Home Assistant did not answer in time".to_string()
    } else if e.is_connect() {
        "Can't reach Home Assistant".to_string()
    } else {
        format!("Home Assistant request failed: {e}")
    };
    AppError::new(StatusCode::BAD_GATEWAY, msg)
}

impl Ha<'_> {
    fn of<'a>(state: &'a AppState, base: &'a str, token: &'a str) -> Ha<'a> {
        Ha {
            http: &state.homeassistant.http,
            base,
            token,
        }
    }

    async fn send(&self, req: reqwest::RequestBuilder) -> AppResult<reqwest::Response> {
        let res = req.bearer_auth(self.token).send().await.map_err(ha_net_error)?;
        if !res.status().is_success() {
            let status = res.status();
            let body = res.text().await.unwrap_or_default();
            return Err(ha_status_error(status, &body));
        }
        Ok(res)
    }

    async fn get(&self, path: &str) -> AppResult<Value> {
        let res = self.send(self.http.get(format!("{}{path}", self.base))).await?;
        res.json().await.map_err(ha_net_error)
    }

    async fn get_text(&self, path: &str) -> AppResult<String> {
        let res = self.send(self.http.get(format!("{}{path}", self.base))).await?;
        let bytes = res.bytes().await.map_err(ha_net_error)?;
        let tail = &bytes[bytes.len().saturating_sub(MAX_LOG_BYTES)..];
        Ok(String::from_utf8_lossy(tail).into_owned())
    }

    async fn call_service(&self, domain: &str, service: &str, data: Value, timeout: Duration) -> AppResult<()> {
        let req = self
            .http
            .post(format!("{}/api/services/{domain}/{service}", self.base))
            .timeout(timeout)
            .json(&data);
        self.send(req).await.map(|_| ())
    }

    /// Runs WebSocket API commands in one connection and returns each `result`.
    async fn ws(&self, commands: &[Value]) -> AppResult<Vec<Value>> {
        tokio::time::timeout(Duration::from_secs(20), self.ws_inner(commands))
            .await
            .map_err(|_| AppError::new(StatusCode::BAD_GATEWAY, "Home Assistant did not answer in time"))?
    }

    async fn ws_inner(&self, commands: &[Value]) -> AppResult<Vec<Value>> {
        let url = ws_url(self.base);
        let (mut sock, _) = tokio_tungstenite::connect_async(url.as_str())
            .await
            .map_err(|e| ws_error(format!("Can't open Home Assistant's WebSocket API: {e}")))?;

        // auth_required → auth → auth_ok
        read_json(&mut sock).await?;
        send_json(&mut sock, json!({ "type": "auth", "access_token": self.token })).await?;
        loop {
            match read_json(&mut sock).await?["type"].as_str() {
                Some("auth_ok") => break,
                Some("auth_invalid") => return Err(ha_status_error(reqwest::StatusCode::UNAUTHORIZED, "")),
                _ => {}
            }
        }

        let mut results = Vec::with_capacity(commands.len());
        for (n, cmd) in commands.iter().enumerate() {
            let id = n as u64 + 1;
            let mut cmd = cmd.clone();
            cmd["id"] = json!(id);
            send_json(&mut sock, cmd).await?;
            let msg = loop {
                let msg = read_json(&mut sock).await?;
                if msg["type"] == "result" && msg["id"].as_u64() == Some(id) {
                    break msg;
                }
            };
            if msg["success"] != true {
                let code = msg.pointer("/error/code").and_then(Value::as_str).unwrap_or("");
                let text = msg
                    .pointer("/error/message")
                    .and_then(Value::as_str)
                    .unwrap_or("command failed");
                let status = match code {
                    "unauthorized" => StatusCode::FORBIDDEN,
                    // Older Home Assistant without this command.
                    "unknown_command" => StatusCode::NOT_IMPLEMENTED,
                    _ => StatusCode::BAD_GATEWAY,
                };
                return Err(AppError::new(status, format!("Home Assistant: {text}")));
            }
            results.push(msg["result"].clone());
        }
        let _ = sock.close(None).await;
        Ok(results)
    }
}

type HaSocket = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

fn ws_error(msg: String) -> AppError {
    AppError::new(StatusCode::BAD_GATEWAY, msg)
}

async fn read_json(sock: &mut HaSocket) -> AppResult<Value> {
    loop {
        match sock.next().await {
            Some(Ok(Message::Text(t))) => {
                return serde_json::from_str(t.as_str())
                    .map_err(|_| ws_error("Home Assistant sent something unexpected".into()));
            }
            Some(Ok(Message::Close(_))) | None => return Err(ws_error("Home Assistant closed the connection".into())),
            Some(Err(e)) => return Err(ws_error(format!("WebSocket error: {e}"))),
            Some(Ok(_)) => {}
        }
    }
}

async fn send_json(sock: &mut HaSocket, v: Value) -> AppResult<()> {
    sock.send(Message::Text(v.to_string().into()))
        .await
        .map_err(|e| ws_error(format!("WebSocket error: {e}")))
}

fn ws_url(base: &str) -> String {
    let rest = base
        .strip_prefix("https://")
        .map(|r| format!("wss://{r}"))
        .or_else(|| base.strip_prefix("http://").map(|r| format!("ws://{r}")))
        .unwrap_or_else(|| base.to_string());
    format!("{rest}/api/websocket")
}

/// `http(s)://host[:port]` with nothing else, or an error the user can act on.
fn normalize_url(raw: &str) -> AppResult<String> {
    let raw = raw.trim().trim_end_matches('/');
    let url = reqwest::Url::parse(raw)
        .map_err(|_| AppError::bad_request("Enter an address like http://192.168.1.20:8123"))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(AppError::bad_request("The address must start with http:// or https://"));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(AppError::bad_request(
            "Leave user names and passwords out of the address",
        ));
    }
    if url.query().is_some() || url.fragment().is_some() || (url.path() != "/" && !url.path().is_empty()) {
        return Err(AppError::bad_request("Enter only the address, without a path"));
    }
    let host = url
        .host_str()
        .ok_or_else(|| AppError::bad_request("The address needs a host"))?;
    Ok(match url.port() {
        Some(p) => format!("{}://{host}:{p}", url.scheme()),
        None => format!("{}://{host}", url.scheme()),
    })
}

/// `2026.12.3` → (2026, 12, 3). Pre-releases (`2026.12.0b1`) compare as their base version.
fn version_key(v: &str) -> Option<(u32, u32, u32)> {
    let mut parts = v.trim().split('.').map(|p| {
        let digits: String = p.chars().take_while(char::is_ascii_digit).collect();
        digits.parse::<u32>().ok()
    });
    Some((parts.next()??, parts.next()??, parts.next().flatten().unwrap_or(0)))
}

fn newer(latest: &str, installed: &str) -> bool {
    matches!((version_key(latest), version_key(installed)), (Some(l), Some(i)) if l > i)
}

fn valid_entity_id(id: &str) -> bool {
    let Some((domain, object)) = id.split_once('.') else {
        return false;
    };
    let ok = |s: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
    };
    ok(domain) && ok(object) && id.len() <= 255
}

/// Domains whose entities have an on/off state worth toggling from Nexus.
const TOGGLE_DOMAINS: &[&str] = &[
    "light",
    "switch",
    "fan",
    "input_boolean",
    "automation",
    "siren",
    "humidifier",
];

/// Strips terminal colour codes from container logs.
fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for c in chars.by_ref() {
                    if ('@'..='~').contains(&c) {
                        break;
                    }
                }
            }
            continue;
        }
        out.push(c);
    }
    out
}

fn last_lines(s: &str, n: usize) -> String {
    let lines: Vec<&str> = s.lines().collect();
    lines[lines.len().saturating_sub(n)..].join("\n")
}

// ---------------------------------------------------------------------------------------------
// Overview

#[derive(Debug, Default, Serialize)]
struct UpdateView {
    entity_id: String,
    title: String,
    installed: Option<String>,
    latest: Option<String>,
    release_url: Option<String>,
    in_progress: bool,
    /// The update can take a backup first.
    backup: bool,
}

#[derive(Debug, Serialize)]
struct View {
    id: String,
    name: String,
    /// `container`, `supervised` (both on this machine) or `remote`.
    source: &'static str,
    /// Address Nexus uses. For instances on this machine it is 127.0.0.1; the panel builds a
    /// link from the machine's own address and `port` instead.
    url: String,
    port: Option<u16>,
    container: Option<LocalHa>,
    saved: bool,
    has_token: bool,
    /// `online`, `offline`, `starting`, `stopped` or `unauthorized`.
    status: &'static str,
    error: Option<String>,
    version: Option<String>,
    latest_version: Option<String>,
    update_available: bool,
    /// What kind of install it is, as far as Nexus can tell: `container`, `supervised`,
    /// `os_or_supervised` or `container_or_core`.
    install_type: Option<&'static str>,
    location_name: Option<String>,
    updates: Vec<UpdateView>,
    entity_count: Option<usize>,
}

fn update_views(states: &[Value]) -> Vec<UpdateView> {
    let mut out: Vec<UpdateView> = states
        .iter()
        .filter(|s| s["entity_id"].as_str().is_some_and(|e| e.starts_with("update.")))
        .filter(|s| s["state"] == "on")
        // UpdateEntityFeature.INSTALL: only updates Home Assistant can install.
        .filter(|s| s["attributes"]["supported_features"].as_u64().unwrap_or(0) & 1 != 0)
        .map(|s| {
            let a = &s["attributes"];
            let features = a["supported_features"].as_u64().unwrap_or(0);
            let str_of = |k: &str| a[k].as_str().map(str::to_string);
            UpdateView {
                entity_id: s["entity_id"].as_str().unwrap_or_default().to_string(),
                title: str_of("title")
                    .or_else(|| str_of("friendly_name"))
                    .unwrap_or_else(|| s["entity_id"].as_str().unwrap_or_default().to_string()),
                installed: str_of("installed_version"),
                latest: str_of("latest_version"),
                release_url: str_of("release_url"),
                in_progress: a["in_progress"].as_bool().unwrap_or(false) || a["in_progress"].is_number(),
                // UpdateEntityFeature.BACKUP
                backup: features & 8 != 0,
            }
        })
        .collect();
    // Home Assistant itself first.
    out.sort_by_key(|u| (!u.entity_id.contains("home_assistant"), u.title.to_lowercase()));
    out
}

async fn view(state: &AppState, i: Instance, latest: Option<String>) -> View {
    let local = i.local.clone();
    let mut v = View {
        id: i.id.clone(),
        name: i.name.clone(),
        source: match &local {
            Some(l) if l.supervised => "supervised",
            Some(_) => "container",
            None => "remote",
        },
        url: i.url.clone(),
        port: local.as_ref().map(|l| l.port),
        saved: i.saved,
        has_token: i.token.is_some(),
        status: "offline",
        error: None,
        version: local.as_ref().and_then(|l| l.version.clone()),
        latest_version: latest.clone(),
        update_available: false,
        install_type: local
            .as_ref()
            .map(|l| if l.supervised { "supervised" } else { "container" }),
        location_name: None,
        updates: Vec::new(),
        entity_count: None,
        container: local.clone(),
    };
    if local.as_ref().is_some_and(|l| !l.running) {
        v.status = "stopped";
    } else if let Some(token) = &i.token {
        let ha = Ha::of(state, &i.url, token);
        let probe = async {
            let config = ha.get("/api/config").await?;
            let states = ha.get("/api/states").await?;
            AppResult::Ok((config, states))
        };
        match tokio::time::timeout(PROBE_TIMEOUT, probe).await {
            Ok(Ok((config, states))) => {
                v.status = "online";
                v.version = config["version"].as_str().map(str::to_string).or(v.version);
                v.location_name = config["location_name"].as_str().map(str::to_string);
                let supervisor = config["components"]
                    .as_array()
                    .is_some_and(|c| c.iter().any(|x| x == "hassio"));
                if v.install_type.is_none() {
                    v.install_type = Some(if supervisor {
                        "os_or_supervised"
                    } else {
                        "container_or_core"
                    });
                }
                let states = states.as_array().cloned().unwrap_or_default();
                v.entity_count = Some(states.len());
                v.updates = update_views(&states);
                if let Some(core) = v
                    .updates
                    .iter()
                    .find(|u| u.entity_id == "update.home_assistant_core_update")
                {
                    v.latest_version = core.latest.clone().or(v.latest_version);
                }
            }
            Ok(Err(AppError(_, msg))) if msg.contains("token") || msg.contains("administrator") => {
                v.status = "unauthorized";
                v.error = Some(msg);
            }
            Ok(Err(AppError(_, msg))) => v.error = Some(msg),
            Err(_) => v.error = Some("Home Assistant did not answer in time".into()),
        }
        if v.status == "offline" && local.is_some() {
            v.status = "starting";
        }
    } else {
        // No token: only check that the web interface answers.
        let ok = state
            .homeassistant
            .http
            .get(format!("{}/manifest.json", i.url))
            .timeout(PROBE_TIMEOUT)
            .send()
            .await
            .is_ok_and(|r| r.status().is_success());
        v.status = if ok {
            "online"
        } else if local.is_some() {
            "starting"
        } else {
            "offline"
        };
    }
    v.update_available = match (&v.latest_version, &v.version) {
        (Some(l), Some(i)) => newer(l, i),
        _ => false,
    } || v
        .updates
        .iter()
        .any(|u| u.entity_id == "update.home_assistant_core_update");
    v
}

/// `GET /api/v1/homeassistant`: every instance this machine knows, with status, plus Home
/// Assistant servers found on the network that aren't connected yet.
pub async fn overview(State(state): State<AppState>) -> AppResult<Json<Value>> {
    enabled(&state)?;
    let list = instances(&state).await;
    let latest = state.homeassistant.latest_version().await;
    let views = futures_util::future::join_all(list.iter().cloned().map(|i| view(&state, i, latest.clone()))).await;

    let has_local = list.iter().any(|i| i.local.is_some());
    let known: Vec<String> = list.iter().map(|i| i.url.clone()).collect();
    let found: Vec<Found> = detect_network(&state)
        .await
        .into_iter()
        .filter(|f| !(f.is_self && has_local))
        .filter(|f| !known.contains(&f.url))
        .collect();

    Ok(Json(json!({
        "instances": views,
        "found": found,
        "latest_version": latest,
        "docker": state.docker.is_some(),
    })))
}

// ---------------------------------------------------------------------------------------------
// Connect, edit, remove

#[derive(Deserialize)]
pub struct Connect {
    name: Option<String>,
    url: Option<String>,
    /// Long-lived access token. On edit: missing keeps the saved one, empty removes it.
    token: Option<String>,
}

/// Checks a token and tells whether it belongs to an administrator.
async fn check_token(state: &AppState, url: &str, token: &str) -> AppResult<bool> {
    let ha = Ha::of(state, url, token);
    ha.get("/api/").await?;
    let user = ha.ws(&[json!({ "type": "auth/current_user" })]).await?;
    Ok(user[0]["is_admin"].as_bool().unwrap_or(false))
}

fn clean_token(t: &str) -> AppResult<String> {
    let t = t.trim();
    if t.len() > 4096 || t.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(AppError::bad_request("That doesn't look like an access token"));
    }
    Ok(t.to_string())
}

fn clean_name(n: Option<&str>, fallback: &str) -> String {
    let n = n.map(str::trim).filter(|n| !n.is_empty()).unwrap_or(fallback);
    n.chars().take(64).collect()
}

/// `POST /api/v1/homeassistant`: connect a Home Assistant by address.
pub async fn add(State(state): State<AppState>, Json(body): Json<Connect>) -> AppResult<Json<Value>> {
    enabled(&state)?;
    let url = normalize_url(body.url.as_deref().unwrap_or_default())?;
    let token = match body.token.as_deref().filter(|t| !t.trim().is_empty()) {
        Some(t) => Some(clean_token(t)?),
        None => None,
    };
    let admin = match &token {
        Some(t) => Some(check_token(&state, &url, t).await?),
        None => None,
    };
    let name = clean_name(body.name.as_deref(), "Home Assistant");

    let mut saved = state.homeassistant.saved.write().await;
    if saved.iter().any(|s| s.url == url) {
        return Err(AppError::new(
            StatusCode::CONFLICT,
            "This Home Assistant is already connected",
        ));
    }
    let base = slug(&name);
    let mut id = base.clone();
    let mut n = 2;
    while saved.iter().any(|s| s.id == id) || id.starts_with("local-") {
        id = format!("{base}-{n}");
        n += 1;
    }
    let mut next = saved.clone();
    next.push(Saved {
        id: id.clone(),
        name,
        url,
        token,
        container: None,
    });
    state.homeassistant.save(&next).await?;
    *saved = next;
    tracing::info!(instance = %id, "Home Assistant connected");
    Ok(Json(json!({ "id": id, "admin": admin })))
}

/// `PUT /api/v1/homeassistant/{id}`: rename, change the address or the token. For an instance
/// found on this machine, the first edit saves it.
pub async fn edit(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<Connect>,
) -> AppResult<Json<Value>> {
    enabled(&state)?;
    let current = instance(&state, &id).await?;
    let url = match &body.url {
        // A container on this machine is always reached the same way.
        Some(u) if current.local.is_none() => normalize_url(u)?,
        _ => current.url.clone(),
    };
    let token = match body.token.as_deref() {
        Some(t) if t.trim().is_empty() => None,
        Some(t) => Some(clean_token(t)?),
        // The saved token only stays with the address it was saved for.
        None if url == current.url => current.token.clone(),
        None => None,
    };
    let admin = match (&token, body.token.as_deref()) {
        (Some(t), Some(_)) => Some(check_token(&state, &url, t).await?),
        _ => None,
    };
    let entry = Saved {
        id: id.clone(),
        name: clean_name(body.name.as_deref(), &current.name),
        url,
        token,
        container: current.local.as_ref().map(|l| l.name.clone()),
    };

    let mut saved = state.homeassistant.saved.write().await;
    if saved
        .iter()
        .any(|s| s.id != id && s.url == entry.url && entry.container.is_none())
    {
        return Err(AppError::new(
            StatusCode::CONFLICT,
            "Another entry already uses this address",
        ));
    }
    let mut next: Vec<Saved> = saved.iter().filter(|s| s.id != id).cloned().collect();
    next.push(entry);
    state.homeassistant.save(&next).await?;
    *saved = next;
    Ok(Json(json!({ "ok": true, "admin": admin })))
}

/// `DELETE /api/v1/homeassistant/{id}`: forget the instance and its token. A container on this
/// machine still shows up afterwards, just without a token.
pub async fn remove(State(state): State<AppState>, Path(id): Path<String>) -> AppResult<Json<Value>> {
    enabled(&state)?;
    let mut saved = state.homeassistant.saved.write().await;
    let next: Vec<Saved> = saved.iter().filter(|s| s.id != id).cloned().collect();
    if next.len() == saved.len() {
        return Err(AppError::not_found("no such Home Assistant"));
    }
    state.homeassistant.save(&next).await?;
    *saved = next;
    Ok(Json(json!({ "ok": true })))
}

// ---------------------------------------------------------------------------------------------
// Actions

#[derive(Deserialize, Default)]
pub struct RestartBody {
    /// Restart the Docker container instead of asking Home Assistant. Works when it hangs.
    #[serde(default)]
    container: bool,
}

/// `POST /api/v1/homeassistant/{id}/restart`
pub async fn restart(
    State(state): State<AppState>,
    Path(id): Path<String>,
    body: Option<Json<RestartBody>>,
) -> AppResult<Json<Value>> {
    enabled(&state)?;
    let i = instance(&state, &id).await?;
    let force_container = body.map(|b| b.container).unwrap_or(false);
    match (&i.token, &i.local) {
        (Some(token), _) if !force_container => {
            let ha = Ha::of(&state, &i.url, token);
            match ha
                .call_service("homeassistant", "restart", json!({}), Duration::from_secs(10))
                .await
            {
                Ok(()) => {}
                // Home Assistant often drops the connection while it goes down.
                Err(AppError(StatusCode::BAD_GATEWAY, m)) if m.contains("in time") || m.contains("failed") => {}
                Err(e) => return Err(e),
            }
            tracing::info!(instance = %id, "Home Assistant restart requested");
            Ok(Json(json!({ "ok": true, "via": "api" })))
        }
        (_, Some(l)) => {
            let d = state
                .docker
                .as_ref()
                .ok_or_else(|| AppError::unavailable("Docker is not reachable on this node"))?;
            d.restart_container(
                &l.id,
                Some(RestartContainerOptions {
                    t: Some(30),
                    signal: None,
                }),
            )
            .await?;
            state.docker_cache.invalidate_list().await;
            tracing::info!(instance = %id, container = %l.name, "Home Assistant container restarted");
            Ok(Json(json!({ "ok": true, "via": "container" })))
        }
        _ => Err(need_token(&i).unwrap_err()),
    }
}

#[derive(Deserialize)]
pub struct InstallBody {
    entity_id: String,
    #[serde(default)]
    backup: bool,
}

/// `POST /api/v1/homeassistant/{id}/update`: install an update offered by an update entity.
pub async fn install_update(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<InstallBody>,
) -> AppResult<Json<Value>> {
    enabled(&state)?;
    if !valid_entity_id(&body.entity_id) || !body.entity_id.starts_with("update.") {
        return Err(AppError::bad_request("not an update entity"));
    }
    let i = instance(&state, &id).await?;
    let token = need_token(&i)?;
    let ha = Ha::of(&state, &i.url, token);
    let mut data = json!({ "entity_id": body.entity_id });
    if body.backup {
        data["backup"] = json!(true);
    }
    // Installing can take many minutes; Home Assistant keeps going after we stop waiting.
    match ha.call_service("update", "install", data, Duration::from_secs(8)).await {
        Ok(()) => {}
        Err(AppError(StatusCode::BAD_GATEWAY, m)) if m.contains("in time") => {}
        Err(e) => return Err(e),
    }
    tracing::info!(instance = %id, entity = %body.entity_id, "Home Assistant update started");
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct LogsQuery {
    lines: Option<usize>,
}

/// `GET /api/v1/homeassistant/{id}/logs`: the last lines of Home Assistant's log.
pub async fn logs(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<LogsQuery>,
) -> AppResult<Json<Value>> {
    enabled(&state)?;
    let i = instance(&state, &id).await?;
    let lines = q.lines.unwrap_or(300).clamp(10, 5000);

    if let (Some(l), Some(d)) = (&i.local, state.docker.as_ref()) {
        let opts = LogsOptions {
            stdout: true,
            stderr: true,
            tail: lines.to_string(),
            ..Default::default()
        };
        let mut stream = d.logs(&l.id, Some(opts));
        let mut buf = Vec::new();
        while let Some(chunk) = stream.next().await {
            buf.extend_from_slice(&chunk?.into_bytes());
            if buf.len() > MAX_LOG_BYTES {
                break;
            }
        }
        let text = strip_ansi(&String::from_utf8_lossy(&buf));
        return Ok(Json(json!({ "source": "container", "text": last_lines(&text, lines) })));
    }

    let token = need_token(&i)?;
    let ha = Ha::of(&state, &i.url, token);
    // Supervisor installs keep the log in the journal; Core and Container write home-assistant.log.
    let (source, text) = match ha.get_text("/api/hassio/core/logs").await {
        Ok(t) => ("supervisor", t),
        Err(_) => ("error_log", ha.get_text("/api/error_log").await?),
    };
    Ok(Json(
        json!({ "source": source, "text": last_lines(&strip_ansi(&text), lines) }),
    ))
}

/// `GET /api/v1/homeassistant/{id}/backups`
pub async fn backups(State(state): State<AppState>, Path(id): Path<String>) -> AppResult<Json<Value>> {
    enabled(&state)?;
    let i = instance(&state, &id).await?;
    let token = need_token(&i)?;
    let ha = Ha::of(&state, &i.url, token);
    let info = ha
        .ws(&[json!({ "type": "backup/info" })])
        .await
        .map_err(|e| older_ha(e, "Backups"))?
        .remove(0);

    let mut list: Vec<Value> = info["backups"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|b| {
            let agents = b["agents"].as_object();
            let size = b["size"]
                .as_f64()
                .or_else(|| agents.map(|a| a.values().filter_map(|x| x["size"].as_f64()).fold(0.0, f64::max)));
            json!({
                "id": b["backup_id"].as_str().or(b["slug"].as_str()),
                "name": b["name"],
                "date": b["date"],
                "size_bytes": size.map(|s| s as u64),
                "locations": agents.map(|a| a.keys().cloned().collect::<Vec<_>>()).unwrap_or_default(),
                "protected": b["protected"].as_bool().unwrap_or_else(|| {
                    agents.is_some_and(|a| a.values().any(|x| x["protected"] == true))
                }),
                "automatic": b["with_automatic_settings"].as_bool().unwrap_or(false),
                "failed_locations": b["failed_agent_ids"],
            })
        })
        .collect();
    list.sort_by(|a, b| b["date"].as_str().cmp(&a["date"].as_str()));
    Ok(Json(json!({
        "backups": list,
        "last_completed_automatic": info["last_completed_automatic_backup"],
        "next_automatic": info["next_automatic_backup"],
        "running": info["state"].as_str().is_some_and(|s| s != "idle"),
    })))
}

fn older_ha(e: AppError, what: &str) -> AppError {
    if e.0 == StatusCode::NOT_IMPLEMENTED {
        AppError::new(
            StatusCode::NOT_IMPLEMENTED,
            format!("{what} need Home Assistant 2025.1 or newer"),
        )
    } else {
        e
    }
}

/// `POST /api/v1/homeassistant/{id}/backups`: start a backup. It runs in Home Assistant; the
/// list shows it once it is done.
pub async fn create_backup(State(state): State<AppState>, Path(id): Path<String>) -> AppResult<Json<Value>> {
    enabled(&state)?;
    let i = instance(&state, &id).await?;
    let token = need_token(&i)?;
    let ha = Ha::of(&state, &i.url, token);
    // The same as "Back up now" in Home Assistant: its automatic-backup locations and contents.
    let started = match ha
        .ws(&[json!({ "type": "backup/generate_with_automatic_settings" })])
        .await
    {
        Ok(r) => r,
        Err(e) if e.0 == StatusCode::NOT_IMPLEMENTED => return Err(older_ha(e, "Backups")),
        Err(_) => {
            // Automatic backups were never set up: back up everything to the local location.
            let agents = ha.ws(&[json!({ "type": "backup/agents/info" })]).await?.remove(0);
            let local = agents["agents"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|a| a["agent_id"].as_str())
                .find(|a| a.ends_with(".local"))
                .ok_or_else(|| AppError::new(StatusCode::BAD_GATEWAY, "Home Assistant has no local backup location"))?
                .to_string();
            ha.ws(&[json!({
                "type": "backup/generate",
                "agent_ids": [local],
                "include_homeassistant": true,
                "include_database": true,
                "name": format!("Nexus backup {}", today()),
            })])
            .await?
        }
    };
    tracing::info!(instance = %id, "Home Assistant backup started");
    Ok(Json(json!({ "ok": true, "job": started[0]["backup_job_id"] })))
}

fn today() -> String {
    let now = time::OffsetDateTime::now_utc();
    format!("{:04}-{:02}-{:02}", now.year(), u8::from(now.month()), now.day())
}

/// `GET /api/v1/homeassistant/{id}/entities`: every entity with its state.
pub async fn entities(State(state): State<AppState>, Path(id): Path<String>) -> AppResult<Json<Value>> {
    enabled(&state)?;
    let i = instance(&state, &id).await?;
    let token = need_token(&i)?;
    let states = Ha::of(&state, &i.url, token).get("/api/states").await?;
    let mut out: Vec<Value> = states
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| {
            let entity_id = s["entity_id"].as_str()?;
            let domain = entity_id.split('.').next().unwrap_or_default();
            let a = &s["attributes"];
            Some(json!({
                "entity_id": entity_id,
                "domain": domain,
                "name": a["friendly_name"].as_str().unwrap_or(entity_id),
                "state": s["state"],
                "unit": a["unit_of_measurement"],
                "device_class": a["device_class"],
                "last_changed": s["last_changed"],
                "toggle": TOGGLE_DOMAINS.contains(&domain) && matches!(s["state"].as_str(), Some("on" | "off")),
            }))
        })
        .collect();
    out.sort_by(|a, b| {
        a["domain"].as_str().cmp(&b["domain"].as_str()).then(
            a["name"]
                .as_str()
                .map(str::to_lowercase)
                .cmp(&b["name"].as_str().map(str::to_lowercase)),
        )
    });
    Ok(Json(json!(out)))
}

/// `POST /api/v1/homeassistant/{id}/entities/{entity_id}/toggle`
pub async fn toggle(
    State(state): State<AppState>,
    Path((id, entity_id)): Path<(String, String)>,
) -> AppResult<Json<Value>> {
    enabled(&state)?;
    let domain = entity_id.split('.').next().unwrap_or_default();
    if !valid_entity_id(&entity_id) || !TOGGLE_DOMAINS.contains(&domain) {
        return Err(AppError::bad_request("This entity can't be switched from Nexus"));
    }
    let i = instance(&state, &id).await?;
    let token = need_token(&i)?;
    Ha::of(&state, &i.url, token)
        .call_service(
            "homeassistant",
            "toggle",
            json!({ "entity_id": entity_id }),
            Duration::from_secs(10),
        )
        .await?;
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn no_labels() -> HashMap<String, String> {
        HashMap::new()
    }

    #[test]
    fn recognizes_home_assistant_images() {
        for img in [
            "ghcr.io/home-assistant/home-assistant:stable",
            "homeassistant/home-assistant:2026.12.1",
            "ghcr.io/home-assistant/qemux86-64-homeassistant:2026.12.1",
            "ghcr.io/home-assistant/raspberrypi4-64-homeassistant",
            "lscr.io/linuxserver/homeassistant:latest",
            "registry.local:5000/home-assistant/home-assistant@sha256:abc",
        ] {
            assert!(is_ha_image(img, &no_labels()), "{img}");
        }
        for img in [
            "ghcr.io/home-assistant/amd64-hassio-supervisor",
            "eclipse-mosquitto:2",
            "esphome/esphome",
            "nginx",
        ] {
            assert!(!is_ha_image(img, &no_labels()), "{img}");
        }
        let labels = HashMap::from([("io.hass.type".to_string(), "core".to_string())]);
        assert!(is_ha_image("custom/whatever", &labels));
    }

    #[test]
    fn reads_version_from_label_or_tag() {
        let labels = HashMap::from([("io.hass.version".to_string(), "2026.12.2".to_string())]);
        assert_eq!(version_from("x:stable", &labels).as_deref(), Some("2026.12.2"));
        assert_eq!(
            version_from("homeassistant/home-assistant:2026.11.0", &no_labels()).as_deref(),
            Some("2026.11.0")
        );
        assert_eq!(version_from("homeassistant/home-assistant:stable", &no_labels()), None);
    }

    #[test]
    fn compares_versions() {
        assert!(newer("2026.12.3", "2026.12.2"));
        assert!(newer("2027.1.0", "2026.12.9"));
        assert!(!newer("2026.12.2", "2026.12.2"));
        assert!(!newer("2026.12.0", "2026.12.1b0"));
        assert!(!newer("stable", "2026.1.0"));
    }

    #[test]
    fn normalizes_addresses() {
        assert_eq!(
            normalize_url("http://192.168.1.20:8123/").unwrap(),
            "http://192.168.1.20:8123"
        );
        assert_eq!(
            normalize_url(" https://ha.example.org ").unwrap(),
            "https://ha.example.org"
        );
        assert_eq!(normalize_url("http://[fd00::2]:8123").unwrap(), "http://[fd00::2]:8123");
        for bad in [
            "ftp://x",
            "http://u:p@x:8123",
            "http://x:8123/lovelace",
            "http://x?a=1",
            "x:8123",
            "",
        ] {
            assert!(normalize_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn websocket_url() {
        assert_eq!(ws_url("http://10.0.0.2:8123"), "ws://10.0.0.2:8123/api/websocket");
        assert_eq!(ws_url("https://ha.example.org"), "wss://ha.example.org/api/websocket");
    }

    #[test]
    fn entity_ids() {
        assert!(valid_entity_id("light.kitchen_ceiling"));
        assert!(valid_entity_id("update.home_assistant_core_update"));
        for bad in ["light", "light.", ".x", "Light.x", "light.a/b", "light.a b", "light..x"] {
            assert!(!valid_entity_id(bad), "{bad}");
        }
    }

    #[test]
    fn strips_colours_and_keeps_tail() {
        assert_eq!(strip_ansi("\u{1b}[32mINFO\u{1b}[0m ok"), "INFO ok");
        assert_eq!(last_lines("a\nb\nc", 2), "b\nc");
        assert_eq!(last_lines("a", 5), "a");
    }

    #[test]
    fn lists_installable_updates_core_first() {
        let states = vec![
            json!({"entity_id": "update.zigbee2mqtt_update", "state": "on", "attributes": {"title": "Zigbee2MQTT", "installed_version": "1", "latest_version": "2", "supported_features": 9}}),
            json!({"entity_id": "update.home_assistant_core_update", "state": "on", "attributes": {"title": "Home Assistant Core", "installed_version": "2026.12.1", "latest_version": "2026.12.2", "supported_features": 11}}),
            json!({"entity_id": "update.esp_firmware", "state": "off", "attributes": {"supported_features": 1}}),
            json!({"entity_id": "update.readonly", "state": "on", "attributes": {"supported_features": 0}}),
            json!({"entity_id": "light.x", "state": "on", "attributes": {}}),
        ];
        let u = update_views(&states);
        assert_eq!(u.len(), 2);
        assert_eq!(u[0].entity_id, "update.home_assistant_core_update");
        assert!(u[0].backup && u[1].backup);
    }

    #[tokio::test]
    async fn token_is_private_and_stays_on_disk() {
        let dir = std::env::temp_dir().join(format!("nexus-ha-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::load(&dir).unwrap();
        let entry = Saved {
            id: "ha".into(),
            name: "HA".into(),
            url: "http://10.0.0.2:8123".into(),
            token: Some("secret-token".into()),
            container: None,
        };
        store.save(std::slice::from_ref(&entry)).await.unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.join("homeassistant.json"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let again = Store::load(&dir).unwrap();
        assert_eq!(again.saved.read().await[0].token.as_deref(), Some("secret-token"));
        std::fs::remove_dir_all(&dir).ok();
    }
}
