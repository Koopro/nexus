//! Defences that sit in front of every route: who may connect, cross-site request checks,
//! browser security headers and the login rate limit.

use std::{
    collections::HashMap,
    net::{IpAddr, SocketAddr},
    sync::Mutex,
    time::{Duration, Instant},
};

use axum::{
    extract::{ConnectInfo, Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use base64::Engine;
use sha2::{Digest, Sha256};

use crate::{AppState, error::AppError};

// ---------------------------------------------------------------------------------------------
// Network allow list

/// An IPv4 or IPv6 network such as `192.168.1.0/24`, or a single address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cidr {
    addr: IpAddr,
    prefix: u8,
}

impl Cidr {
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim();
        let (ip, prefix) = match s.split_once('/') {
            Some((ip, p)) => (ip.parse::<IpAddr>().ok()?, Some(p.parse::<u8>().ok()?)),
            None => (s.parse::<IpAddr>().ok()?, None),
        };
        let max = if ip.is_ipv4() { 32 } else { 128 };
        let prefix = prefix.unwrap_or(max);
        (prefix <= max).then_some(Self { addr: ip, prefix })
    }

    /// Whether every address of `other` is in here too.
    pub fn covers(&self, other: &Cidr) -> bool {
        self.prefix <= other.prefix && self.contains(other.addr)
    }

    pub fn contains(&self, ip: IpAddr) -> bool {
        let ip = canonical(ip);
        match (self.addr, ip) {
            (IpAddr::V4(net), IpAddr::V4(ip)) => {
                let mask = u32::MAX.checked_shl(32 - self.prefix as u32).unwrap_or(0);
                u32::from(net) & mask == u32::from(ip) & mask
            }
            (IpAddr::V6(net), IpAddr::V6(ip)) => {
                let mask = u128::MAX.checked_shl(128 - self.prefix as u32).unwrap_or(0);
                u128::from(net) & mask == u128::from(ip) & mask
            }
            _ => false,
        }
    }
}

/// IPv4 clients on a dual-stack socket show up as `::ffff:a.b.c.d`.
pub fn canonical(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(ip),
        v4 => v4,
    }
}

fn peer(req: &Request) -> Option<IpAddr> {
    req.extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|c| canonical(c.0.ip()))
}

/// Refuses connections from outside `allow_from`. Loopback is always allowed so the machine
/// itself (and a reverse proxy on it) keeps working.
pub async fn allow_list(State(state): State<AppState>, req: Request, next: Next) -> Response {
    let list = &state.cfg.allow_from;
    if !list.is_empty() {
        let ok = peer(&req).is_some_and(|ip| ip.is_loopback() || list.iter().any(|n| n.contains(ip)));
        if !ok {
            return AppError::forbidden("this address is not allowed to reach Nexus").into_response();
        }
    }
    next.run(req).await
}

// ---------------------------------------------------------------------------------------------
// Cross-site request check

fn has_bearer(headers: &HeaderMap) -> bool {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("Bearer "))
}

fn is_websocket(headers: &HeaderMap) -> bool {
    headers
        .get(header::UPGRADE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("websocket"))
}

/// The host part of an origin like `http://192.168.1.10:8790`.
fn origin_authority(origin: &str) -> Option<&str> {
    let rest = origin.split_once("://")?.1;
    (!rest.is_empty() && !rest.contains('/')).then_some(rest)
}

pub fn same_origin_ok(headers: &HeaderMap, allowed: &[String]) -> bool {
    let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) else {
        return false;
    };
    if allowed
        .iter()
        .any(|a| a.trim_end_matches('/').eq_ignore_ascii_case(origin))
    {
        return true;
    }
    let host = headers.get(header::HOST).and_then(|v| v.to_str().ok());
    matches!((origin_authority(origin), host), (Some(o), Some(h)) if o.eq_ignore_ascii_case(h))
}

/// The session cookie is `SameSite=Strict`, but "same site" still includes every other web app
/// on the same IP or domain (another port, another container). Any of those could otherwise
/// post to the API or open a console WebSocket with the user's cookie. So every state-changing
/// request and every WebSocket made with a cookie must come from the panel's own origin.
/// Bearer-token callers (other hubs, scripts) are not browsers and skip this.
pub async fn same_origin(State(state): State<AppState>, req: Request, next: Next) -> Response {
    let headers = req.headers();
    let unsafe_method = !matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS);
    let needs_check =
        req.uri().path().starts_with("/api/") && (unsafe_method || is_websocket(headers)) && !has_bearer(headers);
    if needs_check && !same_origin_ok(headers, &state.cfg.panel.allowed_origins) {
        tracing::warn!(path = %req.uri().path(), origin = ?headers.get(header::ORIGIN), "blocked cross-origin request");
        return AppError::forbidden("cross-origin request blocked").into_response();
    }
    next.run(req).await
}

// ---------------------------------------------------------------------------------------------
// Security headers

/// API answers are data, never pages: even if a node behind the hub returned HTML, the browser
/// must not run it in the hub's origin.
const API_CSP: &str = "default-src 'none'; frame-ancestors 'none'; sandbox";

/// Builds the panel's Content-Security-Policy. Inline scripts that Nuxt writes into index.html
/// are allowed by hash, so nothing else inline can run.
pub fn panel_csp(index_html: &str) -> String {
    let hashes: Vec<String> = inline_scripts(index_html)
        .into_iter()
        .map(|s| {
            let digest = Sha256::digest(s.as_bytes());
            format!(" 'sha256-{}'", base64::engine::general_purpose::STANDARD.encode(digest))
        })
        .collect();
    format!(
        "default-src 'self'; script-src 'self'{}; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; \
         font-src 'self' data:; connect-src 'self' {{WS}}; object-src 'none'; base-uri 'self'; \
         form-action 'self'; frame-ancestors 'none'",
        hashes.concat()
    )
}

/// Bodies of `<script>` tags without a `src`.
fn inline_scripts(html: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = html;
    while let Some(start) = rest.find("<script") {
        rest = &rest[start..];
        let Some(tag_end) = rest.find('>') else { break };
        let tag = &rest[..tag_end];
        let body_start = tag_end + 1;
        let Some(close) = rest[body_start..].find("</script>") else {
            break;
        };
        let body = &rest[body_start..body_start + close];
        if !tag.contains(" src=") && !body.is_empty() {
            out.push(body);
        }
        rest = &rest[body_start + close..];
    }
    out
}

/// Only `[A-Za-z0-9.:-[]]` may go into the policy, so a forged Host header cannot add directives.
fn safe_host(headers: &HeaderMap) -> Option<&str> {
    let h = headers.get(header::HOST)?.to_str().ok()?;
    h.chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | ':' | '-' | '[' | ']'))
        .then_some(h)
}

pub async fn security_headers(State(state): State<AppState>, req: Request, next: Next) -> Response {
    let is_api = req.uri().path().starts_with("/api/");
    // Browsers that predate CSP level 3 do not treat 'self' as covering ws:, so name the host.
    let ws = safe_host(req.headers())
        .map(|h| format!("ws://{h} wss://{h}"))
        .unwrap_or_default();
    let mut res = next.run(req).await;
    let h = res.headers_mut();
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    h.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    h.insert("cross-origin-opener-policy", HeaderValue::from_static("same-origin"));
    let csp = if is_api {
        Some(HeaderValue::from_static(API_CSP))
    } else {
        state
            .panel_csp
            .as_deref()
            .and_then(|p| HeaderValue::from_str(&p.replace("{WS}", &ws)).ok())
    };
    if let Some(csp) = csp {
        h.insert(header::CONTENT_SECURITY_POLICY, csp);
    }
    res
}

// ---------------------------------------------------------------------------------------------
// Login rate limit

const MAX_FAILURES: u32 = 5;
const LOCKOUT: Duration = Duration::from_secs(15 * 60);

/// Failed logins per client address. After five failures in a row an address is locked out
/// for fifteen minutes. Password checks also run at most two at a time, since Argon2 is
/// deliberately expensive and could otherwise be used to tie up the CPU.
pub struct LoginGuard {
    failures: Mutex<HashMap<IpAddr, (u32, Instant)>>,
    pub verify_slots: tokio::sync::Semaphore,
}

impl Default for LoginGuard {
    fn default() -> Self {
        Self {
            failures: Mutex::default(),
            verify_slots: tokio::sync::Semaphore::new(2),
        }
    }
}

impl LoginGuard {
    /// Seconds until this address may try again, if it is locked out.
    pub fn locked(&self, ip: Option<IpAddr>) -> Option<u64> {
        let ip = ip?;
        let m = self.failures.lock().unwrap();
        let (count, last) = m.get(&ip)?;
        let elapsed = last.elapsed();
        (*count >= MAX_FAILURES && elapsed < LOCKOUT).then(|| (LOCKOUT - elapsed).as_secs().max(1))
    }

    pub fn failed(&self, ip: Option<IpAddr>) {
        let Some(ip) = ip else { return };
        let mut m = self.failures.lock().unwrap();
        // Forget stale entries so the map cannot grow without bound.
        if m.len() > 10_000 {
            m.retain(|_, (_, t)| t.elapsed() < LOCKOUT);
        }
        let e = m.entry(ip).or_insert((0, Instant::now()));
        if e.1.elapsed() >= LOCKOUT {
            e.0 = 0;
        }
        e.0 += 1;
        e.1 = Instant::now();
    }

    pub fn succeeded(&self, ip: Option<IpAddr>) {
        if let Some(ip) = ip {
            self.failures.lock().unwrap().remove(&ip);
        }
    }
}

pub fn client_ip(req: &Request) -> Option<IpAddr> {
    peer(req)
}

pub fn too_many_attempts(wait_secs: u64) -> Response {
    let mins = wait_secs.div_ceil(60);
    let mut res = AppError::new(
        StatusCode::TOO_MANY_REQUESTS,
        format!("Too many wrong passwords. Try again in {mins} minute(s)."),
    )
    .into_response();
    if let Ok(v) = HeaderValue::from_str(&wait_secs.to_string()) {
        res.headers_mut().insert(header::RETRY_AFTER, v);
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cidr_matching() {
        let lan = Cidr::parse("192.168.1.0/24").unwrap();
        assert!(lan.contains("192.168.1.77".parse().unwrap()));
        assert!(lan.contains("::ffff:192.168.1.5".parse().unwrap()));
        assert!(!lan.contains("192.168.2.1".parse().unwrap()));
        let one = Cidr::parse("10.0.0.5").unwrap();
        assert!(one.contains("10.0.0.5".parse().unwrap()));
        assert!(!one.contains("10.0.0.6".parse().unwrap()));
        assert!(Cidr::parse("0.0.0.0/0").unwrap().contains("8.8.8.8".parse().unwrap()));
        assert!(Cidr::parse("fd00::/8").unwrap().contains("fd12::1".parse().unwrap()));
        assert!(Cidr::parse("10.0.0.0/33").is_none());
        assert!(Cidr::parse("nonsense").is_none());
    }

    fn headers(origin: Option<&str>, host: &str) -> HeaderMap {
        let mut h = HeaderMap::new();
        h.insert(header::HOST, host.parse().unwrap());
        if let Some(o) = origin {
            h.insert(header::ORIGIN, o.parse().unwrap());
        }
        h
    }

    #[test]
    fn origin_must_match_host() {
        assert!(same_origin_ok(
            &headers(Some("http://192.168.1.10:8790"), "192.168.1.10:8790"),
            &[]
        ));
        assert!(same_origin_ok(&headers(Some("https://nexus.home"), "nexus.home"), &[]));
        // Another app on the same machine is same-site, but not same-origin.
        assert!(!same_origin_ok(
            &headers(Some("http://192.168.1.10:8080"), "192.168.1.10:8790"),
            &[]
        ));
        assert!(!same_origin_ok(&headers(None, "192.168.1.10:8790"), &[]));
        assert!(!same_origin_ok(&headers(Some("null"), "192.168.1.10:8790"), &[]));
        let allowed = vec!["http://localhost:3000".to_string()];
        assert!(same_origin_ok(
            &headers(Some("http://localhost:3000"), "127.0.0.1:8790"),
            &allowed
        ));
    }

    #[test]
    fn csp_hashes_inline_scripts_only() {
        let html = r#"<head><script type="module" src="/_nuxt/a.js"></script><script>window.x=1</script></head>"#;
        assert_eq!(inline_scripts(html), vec!["window.x=1"]);
        let csp = panel_csp(html);
        assert!(csp.contains("'sha256-"));
        assert!(csp.contains("frame-ancestors 'none'"));
    }

    #[test]
    fn login_lockout() {
        let g = LoginGuard::default();
        let ip = Some("192.168.1.9".parse().unwrap());
        for _ in 0..MAX_FAILURES - 1 {
            g.failed(ip);
        }
        assert!(g.locked(ip).is_none());
        g.failed(ip);
        assert!(g.locked(ip).is_some());
        g.succeeded(ip);
        assert!(g.locked(ip).is_none());
    }
}
