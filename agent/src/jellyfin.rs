//! Optional, manual Jellyfin playback summary for a single explicitly paired health monitor.
use std::{
    io::Read,
    net::{IpAddr, SocketAddr},
    path::Path,
    time::{Duration, Instant},
};

use axum::{
    Extension, Json,
    extract::{Path as Id, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use reqwest::{Url, header::HeaderValue};
use serde::{Deserialize, Serialize};

use crate::{
    AppState,
    auth::Principal,
    error::{AppError, AppResult},
    monitor::{self, model::Check},
    users::Role,
};

pub const SETTINGS_FILE: &str = "jellyfin-health.toml";
const TIMEOUT: Duration = Duration::from_secs(5);
const COOLDOWN: Duration = Duration::from_secs(3);
const MAX_RESPONSE: usize = 1024 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    monitor_id: String,
    base_url: String,
    /// Explicit socket address host, not a DNS lookup. Required for HTTPS host names.
    address: Option<IpAddr>,
    api_key: String,
}

struct Endpoint {
    health: Url,
    sessions: Url,
    pinned: Option<SocketAddr>,
}

fn private(ip: IpAddr) -> bool {
    ip.is_loopback()
        || match ip {
            IpAddr::V4(v) => v.is_private() || matches!(v.octets(), [100, 64..=127, _, _]),
            IpAddr::V6(v) => v.is_unique_local(),
        }
}

fn endpoint(base: &str, address: Option<IpAddr>) -> Option<Endpoint> {
    let mut url = Url::parse(base).ok()?;
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || !url
            .path()
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.'))
    {
        return None;
    }
    let literal = url
        .host_str()?
        .trim_start_matches('[')
        .trim_end_matches(']')
        .parse::<IpAddr>()
        .ok();
    let ip = match (literal, address) {
        (Some(a), Some(b)) if a != b => return None,
        (a, b) => a.or(b)?,
    };
    if !private(ip) {
        return None;
    }
    match url.scheme() {
        "https" => {}
        "http" if literal.is_some() && ip.is_loopback() => {}
        _ => return None,
    }
    let port = url.port_or_known_default().filter(|p| *p != 0)?;
    let base_path = url.path().trim_end_matches('/').to_owned();
    url.set_path(&format!("{base_path}/health"));
    let health = url.clone();
    url.set_path(&format!("{base_path}/Sessions"));
    Some(Endpoint {
        health,
        sessions: url,
        pinned: literal.is_none().then_some(SocketAddr::new(ip, port)),
    })
}

pub struct Integration {
    monitor_id: String,
    endpoint: Endpoint,
    authorization: HeaderValue,
    client: reqwest::Client,
    /// Non-blocking permit for one measurement, plus a short cooldown. No result or history kept.
    next: tokio::sync::Mutex<Instant>,
}

impl Integration {
    pub fn load(data_dir: &Path) -> Option<Self> {
        let path = data_dir.join(SETTINGS_FILE);
        let meta = match path.symlink_metadata() {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
            Err(_) => {
                tracing::warn!("Jellyfin playback is off: cannot read its private settings file");
                return None;
            }
        };
        let open = || {
            // The data directory is trusted and not writable by unprivileged users.
            if !meta.is_file() || meta.len() > 4096 {
                return None;
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if meta.permissions().mode() & 0o077 != 0 {
                    return None;
                }
            }
            let mut raw = String::new();
            std::fs::File::open(&path)
                .ok()?
                .take(4097)
                .read_to_string(&mut raw)
                .ok()?;
            if raw.len() > 4096 {
                return None;
            }
            Self::new(toml::from_str(&raw).ok()?)
        };
        let integration = open();
        if integration.is_none() {
            // The TOML parser and URL/client errors may contain sensitive input.
            tracing::warn!("Jellyfin playback is off: check the private settings file and docs/jellyfin.md");
        }
        integration
    }

    fn new(settings: Settings) -> Option<Self> {
        if settings.monitor_id.len() != 12 || !settings.monitor_id.bytes().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let endpoint = endpoint(&settings.base_url, settings.address)?;
        let key = settings.api_key;
        // API keys minted in Jellyfin's dashboard are hexadecimal. In particular, do not allow
        // an arbitrary value to alter the Authorization parameter list.
        if key.len() != 32 || !key.bytes().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let mut authorization = HeaderValue::from_str(&format!(
            "MediaBrowser Token=\"{key}\", Client=\"Nexus\", Device=\"Nexus Hub\", DeviceId=\"nexus-health\", Version=\"{}\"", crate::VERSION
        ))
        .ok()?;
        authorization.set_sensitive(true);
        let client = crate::http_client(|| {
            let client = reqwest::Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(TIMEOUT)
                .pool_max_idle_per_host(0);
            if let Some(addr) = endpoint.pinned {
                // All requests use this host; TLS still verifies the configured host name.
                client.resolve(endpoint.health.host_str().unwrap(), addr)
            } else {
                client
            }
        })
        .ok()?;
        Some(Self {
            monitor_id: settings.monitor_id,
            endpoint,
            authorization,
            client,
            next: tokio::sync::Mutex::new(Instant::now()),
        })
    }

    pub fn matches(&self, id: &str, check: &Check) -> bool {
        id == self.monitor_id
            && matches!(check, Check::Http { url, method, ignore_tls: false, .. }
                if method == "GET" && Url::parse(url).is_ok_and(|u| u == self.endpoint.health))
    }

    async fn playback(&self) -> Option<Counts> {
        let mut reply = self
            .client
            .get(self.endpoint.sessions.clone())
            .header(header::AUTHORIZATION, self.authorization.clone())
            .header(header::ACCEPT, "application/json")
            .send()
            .await
            .ok()?;
        if reply.status() != StatusCode::OK || reply.content_length().is_some_and(|n| n > MAX_RESPONSE as u64) {
            return None;
        }
        let mut json = Vec::new();
        while let Some(chunk) = reply.chunk().await.ok()? {
            if chunk.len() > MAX_RESPONSE.saturating_sub(json.len()) {
                return None;
            }
            json.extend_from_slice(&chunk);
        }
        summarize(&json)
    }
}

/// A typed object marks that the session has media, without deserializing its title or fields.
#[derive(Deserialize)]
struct PlayingItem {}
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct SessionView {
    now_playing_item: Option<PlayingItem>,
    play_state: Option<PlayState>,
}
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct PlayState {
    is_paused: bool,
    play_method: Option<PlayMethod>,
}
#[derive(Deserialize)]
enum PlayMethod {
    DirectPlay,
    DirectStream,
    Transcode,
    #[serde(other)]
    Unknown,
}

#[derive(Default, Debug, Serialize, PartialEq, Eq)]
struct Counts {
    active: usize,
    direct_play: usize,
    direct_stream: usize,
    transcode: usize,
    unknown: usize,
}

fn summarize(json: &[u8]) -> Option<Counts> {
    let sessions: Vec<SessionView> = serde_json::from_slice(json).ok()?;
    let mut counts = Counts::default();
    for session in sessions.into_iter().filter(|s| s.now_playing_item.is_some()) {
        // With a playing item but no PlayState, active vs paused is genuinely unavailable.
        let play_state = session.play_state?;
        if play_state.is_paused {
            continue;
        }
        counts.active += 1;
        match play_state.play_method.unwrap_or(PlayMethod::Unknown) {
            PlayMethod::DirectPlay => counts.direct_play += 1,
            PlayMethod::DirectStream => counts.direct_stream += 1,
            PlayMethod::Transcode => counts.transcode += 1,
            PlayMethod::Unknown => counts.unknown += 1,
        }
    }
    Some(counts)
}

#[derive(Serialize)]
struct Measurement {
    sampled_at: i64,
    #[serde(flatten)]
    counts: Counts,
}

pub async fn measure(
    State(st): State<AppState>,
    Extension(who): Extension<Principal>,
    Id(id): Id<String>,
) -> AppResult<Response> {
    if !matches!(who, Principal::User(u) if u.role == Role::Admin) {
        return Err(AppError::forbidden(
            "Jellyfin playback requires a signed-in panel administrator",
        ));
    }
    let integration = st
        .jellyfin
        .as_ref()
        .ok_or_else(|| AppError::not_found("Jellyfin playback is not configured for this monitor"))?;
    let m = st
        .monitoring
        .monitor(&id)
        .await
        .filter(|m| integration.matches(&id, &m.check))
        .ok_or_else(|| AppError::not_found("Jellyfin playback is not configured for this monitor"))?;
    if m.paused {
        return Err(AppError::unavailable("This monitor is paused"));
    }
    let busy = || {
        AppError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "Wait a few seconds before measuring again",
        )
    };
    let mut next = integration.next.try_lock().map_err(|_| busy())?;
    if *next > Instant::now() {
        return Err(busy());
    }
    let counts = integration.playback().await;
    *next = Instant::now() + COOLDOWN;
    let counts = counts.ok_or_else(|| AppError::unavailable("Jellyfin playback information is unavailable"))?;
    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        Json(Measurement {
            sampled_at: monitor::now(),
            counts,
        }),
    )
        .into_response())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn endpoint_pins_private_tls_and_only_allows_loopback_plaintext() {
        let ip = "192.168.10.18".parse().ok();
        let endpoints = endpoint("https://media.example.test/jellyfin/", ip).unwrap();
        assert_eq!(endpoints.pinned.unwrap().to_string(), "192.168.10.18:443");
        assert_eq!(
            endpoints.sessions.as_str(),
            "https://media.example.test/jellyfin/Sessions"
        );
        assert_eq!(endpoints.health.as_str(), "https://media.example.test/jellyfin/health");
        let v6 = endpoint("http://[::1]:8096", None).unwrap();
        assert!(v6.pinned.is_none());
        for denied in [
            "http://192.168.10.18:8096",
            "https://8.8.8.8",
            "https://169.254.169.254",
            "https://[::ffff:192.168.10.18]",
            "http://media.example.test",
            "https://example.test",
            "https://user:pass@192.168.10.18",
            "https://192.168.10.18/?token=no",
            "https://192.168.10.18/#x",
        ] {
            assert!(endpoint(denied, None).is_none());
        }
        assert!(endpoint("https://10.0.0.1", ip).is_none());
    }

    #[test]
    fn returns_counts_only_and_never_treats_invalid_data_as_no_playback() {
        let report = json!([
            {"NowPlayingItem":{"Name":"PRIVATE_TITLE"},"PlayState":{"IsPaused":false,"PlayMethod":"DirectPlay"},"UserName":"PRIVATE_USER"},
            {"NowPlayingItem":{},"PlayState":{"IsPaused":false,"PlayMethod":"DirectStream"}},
            {"NowPlayingItem":{},"PlayState":{"IsPaused":false,"PlayMethod":"Transcode"}},
            {"NowPlayingItem":{},"PlayState":{"IsPaused":false,"PlayMethod":"Future"}},
            {"NowPlayingItem":{},"PlayState":{"IsPaused":true,"PlayMethod":"DirectPlay"}},
            {"NowPlayingItem":null},
            {"UserName":"IDLE_USER"}
        ]);
        let counts = summarize(&serde_json::to_vec(&report).unwrap()).unwrap();
        assert_eq!(
            counts,
            Counts {
                active: 4,
                direct_play: 1,
                direct_stream: 1,
                transcode: 1,
                unknown: 1
            }
        );
        assert!(!serde_json::to_string(&counts).unwrap().contains("PRIVATE"));
        assert_eq!(summarize(b"[]"), Some(Counts::default()));
        assert!(summarize(br#"[{"NowPlayingItem":{}}]"#).is_none());
        assert!(summarize(br#"[{"NowPlayingItem":{},"PlayState":{"IsPaused":"not-a-bool"}}]"#).is_none());
        assert!(summarize(b"{\"error\":\"not authorized\"}").is_none());
    }
}
