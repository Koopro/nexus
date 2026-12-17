//! Two ways in: the node's bearer token (hub to node, scripts) or a panel session cookie.

use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};

use argon2::{Argon2, PasswordHash, PasswordVerifier};
use axum::{
    Json,
    extract::{Request, State},
    http::{HeaderMap, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use axum_extra::extract::cookie::{Cookie, CookieJar, SameSite};
use serde::Deserialize;
use serde_json::json;
use subtle::ConstantTimeEq;

use crate::{AppState, error::AppError, security};

pub const COOKIE: &str = "nexus_session";

#[derive(Default)]
pub struct Sessions {
    map: Mutex<HashMap<String, Instant>>,
}

impl Sessions {
    pub fn create(&self, ttl: Duration) -> String {
        let mut bytes = [0u8; 32];
        rand::fill(&mut bytes);
        let token = hex::encode(bytes);
        let mut m = self.map.lock().unwrap();
        let now = Instant::now();
        m.retain(|_, exp| *exp > now);
        m.insert(token.clone(), now + ttl);
        token
    }
    pub fn valid(&self, token: &str) -> bool {
        let m = self.map.lock().unwrap();
        m.get(token).is_some_and(|exp| *exp > Instant::now())
    }
    pub fn remove(&self, token: &str) {
        self.map.lock().unwrap().remove(token);
    }
}

pub fn token_matches(given: &str, expected: &str) -> bool {
    given.as_bytes().ct_eq(expected.as_bytes()).into()
}

fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
}

pub fn is_authorized(state: &AppState, headers: &HeaderMap, jar: &CookieJar) -> bool {
    if let Some(t) = bearer(headers) {
        return token_matches(t, &state.cfg.agent_token);
    }
    state.cfg.panel.enabled && jar.get(COOKIE).is_some_and(|c| state.sessions.valid(c.value()))
}

pub async fn require_auth(State(state): State<AppState>, jar: CookieJar, req: Request, next: Next) -> Response {
    if is_authorized(&state, req.headers(), &jar) {
        next.run(req).await
    } else {
        AppError::new(StatusCode::UNAUTHORIZED, "not signed in").into_response()
    }
}

#[derive(Deserialize)]
pub struct Login {
    password: String,
}

pub async fn login(State(state): State<AppState>, jar: CookieJar, req: Request) -> Response {
    let Some(hash) = state.setup.password_hash().await else {
        return AppError::new(
            StatusCode::CONFLICT,
            "Nexus is not set up yet. Choose a password first.",
        )
        .into_response();
    };
    let ip = security::client_ip(&req);
    if let Some(wait) = state.login_guard.locked(ip) {
        return security::too_many_attempts(wait);
    }
    let forwarded_https = forwarded_https(req.headers());
    let body = match axum::body::to_bytes(req.into_body(), 64 * 1024).await {
        Ok(b) => b,
        Err(_) => return AppError::bad_request("request too large").into_response(),
    };
    let Ok(Login { password }) = serde_json::from_slice::<Login>(&body) else {
        return AppError::bad_request("expected {\"password\": \"...\"}").into_response();
    };

    let ok = {
        // Argon2 takes tens of milliseconds of CPU on purpose; keep it off the async threads
        // and limit how many run at once.
        let Ok(_slot) = state.login_guard.verify_slots.acquire().await else {
            return AppError::unavailable("shutting down").into_response();
        };
        tokio::task::spawn_blocking(move || {
            PasswordHash::new(&hash).is_ok_and(|h| Argon2::default().verify_password(password.as_bytes(), &h).is_ok())
        })
        .await
        .unwrap_or(false)
    };
    if !ok {
        state.login_guard.failed(ip);
        tracing::warn!(client = ?ip, "failed panel login");
        // Slow down guessing.
        tokio::time::sleep(Duration::from_millis(1500)).await;
        if let Some(wait) = state.login_guard.locked(ip) {
            return security::too_many_attempts(wait);
        }
        return AppError::new(StatusCode::UNAUTHORIZED, "wrong password").into_response();
    }
    state.login_guard.succeeded(ip);
    tracing::info!(client = ?ip, "panel login");
    (start_session(&state, jar, forwarded_https), Json(json!({ "ok": true }))).into_response()
}

/// True when an HTTPS reverse proxy in front of Nexus says the browser connected over HTTPS.
pub fn forwarded_https(headers: &HeaderMap) -> bool {
    headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("https"))
}

/// Creates a panel session and adds its cookie. `https` marks it Secure even if
/// `secure_cookies` is off, for a panel behind an HTTPS reverse proxy.
pub fn start_session(state: &AppState, jar: CookieJar, https: bool) -> CookieJar {
    let ttl = Duration::from_secs(state.cfg.panel.session_hours * 3600);
    let token = state.sessions.create(ttl);
    let cookie = Cookie::build((COOKIE, token))
        .http_only(true)
        .same_site(SameSite::Strict)
        .secure(state.cfg.panel.secure_cookies || https)
        .path("/")
        .max_age(time_dur(ttl))
        .build();
    jar.add(cookie)
}

fn time_dur(d: Duration) -> time::Duration {
    time::Duration::seconds(d.as_secs() as i64)
}

pub async fn logout(State(state): State<AppState>, jar: CookieJar) -> Response {
    if let Some(c) = jar.get(COOKIE) {
        state.sessions.remove(c.value());
    }
    (
        jar.remove(Cookie::build(COOKIE).path("/").build()),
        Json(json!({ "ok": true })),
    )
        .into_response()
}

pub async fn me(State(state): State<AppState>, headers: HeaderMap, jar: CookieJar) -> Json<serde_json::Value> {
    Json(json!({ "authenticated": is_authorized(&state, &headers, &jar) }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_comparison() {
        assert!(token_matches("abc", "abc"));
        assert!(!token_matches("abc", "abd"));
        assert!(!token_matches("ab", "abc"));
    }

    #[test]
    fn sessions_expire_and_revoke() {
        let s = Sessions::default();
        let t = s.create(Duration::from_secs(60));
        assert!(s.valid(&t));
        s.remove(&t);
        assert!(!s.valid(&t));
        let short = s.create(Duration::ZERO);
        assert!(!s.valid(&short));
    }
}
