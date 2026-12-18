//! The customizable start dashboard: its layout, app icons and app status, kept on the hub.
//!
//! The panel owns the layout's shape; the hub only stores it, so new widget types need no
//! agent change. App icons are fetched once by the hub and served from its own origin, which
//! keeps the panel's CSP strict (`img-src 'self'`) and lets icons work on an offline LAN later.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use axum::{
    Json,
    body::Bytes,
    extract::{Query, State},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::RwLock;

use crate::{
    AppState,
    error::{AppError, AppResult},
    setup::write_private,
};

/// Where the community icon set lives (homarr-labs/dashboard-icons, served by jsDelivr).
const ICON_CDN: &str = "https://cdn.jsdelivr.net/gh/homarr-labs/dashboard-icons";
const MAX_LAYOUT: usize = 512 * 1024;
const MAX_ICON: usize = 1024 * 1024;
const CATALOG_TTL: Duration = Duration::from_secs(7 * 24 * 3600);
const MAX_PINGS: usize = 64;
/// How long an icon that could not be found is not asked for again.
const MISS_TTL: Duration = Duration::from_secs(15 * 60);

pub struct Dashboard {
    path: PathBuf,
    icons: PathBuf,
    layout: RwLock<Value>,
    /// Icons recently not found, so a page full of letter tiles does not refetch them each load.
    misses: std::sync::Mutex<std::collections::HashMap<String, Instant>>,
    /// HTTP client for app checks and icons. Home-lab apps often use self-signed
    /// certificates, so a status check must not fail on those.
    http: reqwest::Client,
}

impl Dashboard {
    pub fn load(data_dir: &Path) -> anyhow::Result<Arc<Self>> {
        let path = data_dir.join("dashboard.json");
        let layout = match std::fs::read(&path) {
            Ok(b) => serde_json::from_slice(&b).unwrap_or_else(|e| {
                tracing::warn!("ignoring unreadable {}: {e}", path.display());
                Value::Null
            }),
            Err(_) => Value::Null,
        };
        let http = crate::http_client(|| {
            reqwest::Client::builder()
                .danger_accept_invalid_certs(true)
                .connect_timeout(Duration::from_secs(3))
                .timeout(Duration::from_secs(6))
                .redirect(reqwest::redirect::Policy::limited(3))
                .user_agent(concat!("Nexus/", env!("CARGO_PKG_VERSION")))
        })?;
        Ok(Arc::new(Self {
            icons: data_dir.join("icons"),
            path,
            layout: RwLock::new(layout),
            misses: Default::default(),
            http,
        }))
    }
}

/// `GET /api/dashboard`: the saved layout, or `null` before the first save.
pub async fn get(State(state): State<AppState>) -> Json<Value> {
    Json(state.dashboard.layout.read().await.clone())
}

/// `PUT /api/dashboard`: replaces the whole layout.
pub async fn put(State(state): State<AppState>, body: Bytes) -> AppResult<Json<Value>> {
    if body.len() > MAX_LAYOUT {
        return Err(AppError::bad_request("dashboard is too large"));
    }
    let value: Value =
        serde_json::from_slice(&body).map_err(|e| AppError::bad_request(format!("invalid JSON: {e}")))?;
    if !value.is_object() {
        return Err(AppError::bad_request("dashboard must be a JSON object"));
    }
    let d = &state.dashboard;
    let mut layout = d.layout.write().await;
    let path = d.path.clone();
    let bytes = serde_json::to_vec_pretty(&value).map_err(anyhow::Error::from)?;
    tokio::task::spawn_blocking(move || write_private(&path, &bytes))
        .await
        .map_err(anyhow::Error::from)??;
    *layout = value;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct IconQuery {
    /// A name from the icon set ("jellyfin") or an http(s) URL of an image.
    src: String,
}

/// `GET /api/dashboard/icon?src=…`: the image, fetched once and then served from disk.
pub async fn icon(State(state): State<AppState>, Query(q): Query<IconQuery>) -> AppResult<Response> {
    let d = &state.dashboard;
    let src = q.src.trim();
    let candidates: Vec<String> = if src.starts_with("http://") || src.starts_with("https://") {
        reqwest::Url::parse(src).map_err(|_| AppError::bad_request("not a valid URL"))?;
        vec![src.to_string()]
    } else if is_icon_name(src) {
        vec![format!("{ICON_CDN}/svg/{src}.svg"), format!("{ICON_CDN}/png/{src}.png")]
    } else {
        return Err(AppError::bad_request("icon must be an icon name or an http(s) URL"));
    };

    let key = hex::encode(Sha256::digest(src.as_bytes()));
    let file = d.icons.join(&key[..32]);
    if let Ok(bytes) = tokio::fs::read(&file).await
        && let Some(ct) = sniff_image(&bytes)
    {
        return Ok(image_response(ct, bytes));
    }

    if d.recent_miss(&key) {
        return Err(AppError::not_found("icon not found"));
    }
    for url in candidates {
        let Ok(res) = d.http.get(&url).send().await else {
            continue;
        };
        if !res.status().is_success() {
            continue;
        }
        let Ok(bytes) = read_limited(res, MAX_ICON).await else {
            continue;
        };
        // Trust the bytes, not the server's Content-Type: only real images are cached and served.
        let Some(ct) = sniff_image(&bytes) else { continue };
        let (path, data) = (file.clone(), bytes.clone());
        let _ = tokio::task::spawn_blocking(move || write_private(&path, &data)).await;
        return Ok(image_response(ct, bytes));
    }
    d.misses.lock().unwrap().insert(key, Instant::now());
    Err(AppError::not_found("icon not found"))
}

impl Dashboard {
    fn recent_miss(&self, key: &str) -> bool {
        let mut m = self.misses.lock().unwrap();
        m.retain(|_, t| t.elapsed() < MISS_TTL);
        m.contains_key(key)
    }
}

/// `GET /api/dashboard/icons`: names in the icon set, for the icon picker.
pub async fn catalog(State(state): State<AppState>) -> AppResult<Response> {
    let d = &state.dashboard;
    let file = d.icons.join("catalog.json");
    let fresh = tokio::fs::metadata(&file)
        .await
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age < CATALOG_TTL);
    if fresh && let Ok(bytes) = tokio::fs::read(&file).await {
        return Ok(json_bytes(bytes));
    }
    match fetch_catalog(&d.http).await {
        Ok(names) => {
            let bytes = serde_json::to_vec(&names).map_err(anyhow::Error::from)?;
            let (path, data) = (file, bytes.clone());
            let _ = tokio::task::spawn_blocking(move || write_private(&path, &data)).await;
            Ok(json_bytes(bytes))
        }
        // Offline: an old list is better than none.
        Err(e) => match tokio::fs::read(&file).await {
            Ok(bytes) => Ok(json_bytes(bytes)),
            Err(_) => Err(AppError::unavailable(format!("icon list not reachable: {e:#}"))),
        },
    }
}

async fn fetch_catalog(http: &reqwest::Client) -> anyhow::Result<Vec<String>> {
    #[derive(Deserialize)]
    struct Tree {
        #[serde(default)]
        svg: Vec<String>,
        #[serde(default)]
        png: Vec<String>,
    }
    let res = http
        .get(format!("{ICON_CDN}/tree.json"))
        .timeout(Duration::from_secs(20))
        .send()
        .await?
        .error_for_status()?;
    let tree: Tree = serde_json::from_slice(&read_limited(res, 4 * 1024 * 1024).await?)?;
    let mut names: Vec<String> = tree
        .svg
        .iter()
        .chain(&tree.png)
        .filter_map(|f| f.rsplit_once('.').map(|(n, _)| n.to_string()))
        .filter(|n| is_icon_name(n))
        .collect();
    names.sort();
    names.dedup();
    Ok(names)
}

#[derive(Deserialize)]
pub struct PingRequest {
    urls: Vec<String>,
}

/// `POST /api/dashboard/ping`: is each app answering? Any HTTP response counts as up, since a
/// login page (401) or a redirect still means the app runs.
pub async fn ping(State(state): State<AppState>, Json(req): Json<PingRequest>) -> AppResult<Json<Value>> {
    if req.urls.len() > MAX_PINGS {
        return Err(AppError::bad_request(format!("at most {MAX_PINGS} apps at once")));
    }
    let http = state.dashboard.http.clone();
    let checks = req.urls.into_iter().map(|url| {
        let http = http.clone();
        async move {
            if reqwest::Url::parse(&url)
                .map(|u| !matches!(u.scheme(), "http" | "https"))
                .unwrap_or(true)
            {
                return json!({ "url": url, "up": false, "error": "not an http(s) URL" });
            }
            let start = Instant::now();
            match http.get(&url).send().await {
                Ok(res) => json!({
                    "url": url,
                    "up": !res.status().is_server_error(),
                    "status": res.status().as_u16(),
                    "ms": start.elapsed().as_millis() as u64,
                }),
                Err(e) => json!({ "url": url, "up": false, "error": short_error(&e) }),
            }
        }
    });
    Ok(Json(Value::Array(futures_util::future::join_all(checks).await)))
}

fn short_error(e: &reqwest::Error) -> &'static str {
    if e.is_timeout() {
        "timed out"
    } else if e.is_connect() {
        "connection refused or host unreachable"
    } else {
        "request failed"
    }
}

/// Icon-set names: lowercase letters, digits and dashes, like `home-assistant`.
fn is_icon_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 80
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

async fn read_limited(mut res: reqwest::Response, max: usize) -> anyhow::Result<Vec<u8>> {
    let mut out = Vec::new();
    while let Some(chunk) = res.chunk().await? {
        anyhow::ensure!(out.len() + chunk.len() <= max, "response too large");
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

/// Content type of an image, from its first bytes. `None` for anything that is not an image.
fn sniff_image(b: &[u8]) -> Option<&'static str> {
    if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if b.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else if b.starts_with(b"GIF8") {
        Some("image/gif")
    } else if b.len() > 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        Some("image/webp")
    } else if b.starts_with(&[0, 0, 1, 0]) {
        Some("image/x-icon")
    } else {
        let head = String::from_utf8_lossy(&b[..b.len().min(1024)]).to_ascii_lowercase();
        let head = head.trim_start_matches('\u{feff}').trim_start();
        (head.starts_with("<svg") || (head.starts_with("<?xml") && head.contains("<svg"))).then_some("image/svg+xml")
    }
}

fn image_response(ct: &'static str, bytes: Vec<u8>) -> Response {
    let mut res = (StatusCode::OK, bytes).into_response();
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(ct));
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=604800"),
    );
    res
}

fn json_bytes(bytes: Vec<u8>) -> Response {
    ([(header::CONTENT_TYPE, "application/json")], bytes).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_sniffing() {
        assert!(is_icon_name("home-assistant"));
        assert!(!is_icon_name("../etc/passwd"));
        assert!(!is_icon_name("Jellyfin"));
        assert_eq!(sniff_image(b"\x89PNG\r\n\x1a\nxxxx"), Some("image/png"));
        assert_eq!(
            sniff_image(b"  <svg xmlns='http://www.w3.org/2000/svg'/>"),
            Some("image/svg+xml")
        );
        assert_eq!(sniff_image(b"<?xml version='1.0'?><svg/>"), Some("image/svg+xml"));
        assert_eq!(sniff_image(b"<html><script>alert(1)</script>"), None);
    }

    #[tokio::test]
    async fn layout_survives_restart() {
        let dir = std::env::temp_dir().join(format!("nexus-dash-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let d = Dashboard::load(&dir).unwrap();
        assert!(d.layout.read().await.is_null());
        std::fs::write(dir.join("dashboard.json"), br#"{"widgets":[]}"#).unwrap();
        let d = Dashboard::load(&dir).unwrap();
        assert_eq!(*d.layout.read().await, json!({ "widgets": [] }));
        std::fs::remove_dir_all(dir).ok();
    }
}
