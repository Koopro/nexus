//! Two ways in: the node's bearer token (hub to node, scripts) or a panel session cookie,
//! which belongs to one account and carries its role.

use std::{
    collections::HashMap,
    net::IpAddr,
    sync::Mutex,
    time::{Duration, Instant},
};

use axum::{
    Json,
    extract::{Request, State},
    http::{HeaderMap, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use axum_extra::extract::cookie::{Cookie, CookieJar, SameSite};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::{
    AppState, apikeys, audit,
    error::AppError,
    roles, security,
    users::{self, PublicUser, Role, User},
};

pub const COOKIE: &str = "nexus_session";
/// Time to enter the second factor after the password.
const CHALLENGE_TTL: Duration = Duration::from_secs(5 * 60);
const CHALLENGE_TRIES: u32 = 5;

struct Session {
    user_id: String,
    expires: Instant,
    created: u64,
    last_seen: u64,
    ip: Option<String>,
    agent: String,
}

/// A session as its owner sees it in the list of signed-in devices.
#[derive(Serialize)]
pub struct SessionInfo {
    /// Not the token: a hash of it, safe to show and to name in a revoke request.
    pub id: String,
    pub created: u64,
    pub last_seen: u64,
    pub ip: Option<String>,
    pub agent: String,
    pub current: bool,
}

struct Challenge {
    user_id: String,
    expires: Instant,
    tries: u32,
}

#[derive(Default)]
pub struct Sessions {
    map: Mutex<HashMap<String, Session>>,
    challenges: Mutex<HashMap<String, Challenge>>,
}

fn new_token() -> String {
    let mut bytes = [0u8; 32];
    rand::fill(&mut bytes);
    hex::encode(bytes)
}

pub fn session_id(token: &str) -> String {
    hex::encode(&Sha256::digest(token.as_bytes())[..8])
}

/// A session written down for the restart into a new version (see `handover`).
#[derive(Serialize, Deserialize)]
struct Handed {
    token: String,
    user_id: String,
    /// Seconds left.
    left: u64,
    created: u64,
    last_seen: u64,
    ip: Option<String>,
    agent: String,
}

/// Sessions live in memory only. When Nexus restarts into an update it writes them to this
/// file (mode 600, in data_dir next to the account store) and the new process reads and deletes
/// it at once, so nobody is signed out by an update. A stale file is ignored.
const HANDOVER: &str = "sessions-handover.json";
const HANDOVER_MAX_AGE: Duration = Duration::from_secs(120);

impl Sessions {
    pub fn handover(&self, data_dir: &std::path::Path) {
        let now = Instant::now();
        let list: Vec<Handed> = self
            .map
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, s)| s.expires > now)
            .map(|(t, s)| Handed {
                token: t.clone(),
                user_id: s.user_id.clone(),
                left: (s.expires - now).as_secs(),
                created: s.created,
                last_seen: s.last_seen,
                ip: s.ip.clone(),
                agent: s.agent.clone(),
            })
            .collect();
        if let Ok(b) = serde_json::to_vec(&list) {
            let _ = crate::setup::write_private(&data_dir.join(HANDOVER), &b);
        }
    }

    /// Takes over the sessions an update restart handed over, if the file is fresh.
    pub fn take_over(data_dir: &std::path::Path) -> Self {
        let me = Self::default();
        let path = data_dir.join(HANDOVER);
        let fresh = std::fs::metadata(&path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age < HANDOVER_MAX_AGE);
        let list: Vec<Handed> = if fresh {
            std::fs::read(&path)
                .ok()
                .and_then(|b| serde_json::from_slice(&b).ok())
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let _ = std::fs::remove_file(&path);
        let now = Instant::now();
        let mut m = me.map.lock().unwrap();
        for h in list {
            m.insert(
                h.token,
                Session {
                    user_id: h.user_id,
                    expires: now + Duration::from_secs(h.left),
                    created: h.created,
                    last_seen: h.last_seen,
                    ip: h.ip,
                    agent: h.agent,
                },
            );
        }
        drop(m);
        me
    }

    pub fn create(&self, user_id: &str, ttl: Duration, ip: Option<IpAddr>, agent: &str) -> String {
        let token = new_token();
        let mut m = self.map.lock().unwrap();
        let now = Instant::now();
        m.retain(|_, s| s.expires > now);
        m.insert(
            token.clone(),
            Session {
                user_id: user_id.to_owned(),
                expires: now + ttl,
                created: users::now(),
                last_seen: users::now(),
                ip: ip.map(|i| i.to_string()),
                agent: agent.chars().take(200).collect(),
            },
        );
        token
    }

    /// The account behind a live session, marking it as used.
    pub fn user_of(&self, token: &str) -> Option<String> {
        let mut m = self.map.lock().unwrap();
        let s = m.get_mut(token)?;
        if s.expires <= Instant::now() {
            m.remove(token);
            return None;
        }
        s.last_seen = users::now();
        Some(s.user_id.clone())
    }

    pub fn remove(&self, token: &str) {
        self.map.lock().unwrap().remove(token);
    }

    pub fn list(&self, user_id: &str, current: Option<&str>) -> Vec<SessionInfo> {
        let now = Instant::now();
        let mut v: Vec<SessionInfo> = self
            .map
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, s)| s.user_id == user_id && s.expires > now)
            .map(|(t, s)| SessionInfo {
                id: session_id(t),
                created: s.created,
                last_seen: s.last_seen,
                ip: s.ip.clone(),
                agent: s.agent.clone(),
                current: current == Some(t.as_str()),
            })
            .collect();
        v.sort_by_key(|s| std::cmp::Reverse(s.last_seen));
        v
    }

    pub fn count(&self, user_id: &str) -> usize {
        let now = Instant::now();
        self.map
            .lock()
            .unwrap()
            .values()
            .filter(|s| s.user_id == user_id && s.expires > now)
            .count()
    }

    /// Ends one of the user's sessions by its public id.
    pub fn revoke(&self, user_id: &str, id: &str) -> bool {
        let mut m = self.map.lock().unwrap();
        let before = m.len();
        m.retain(|t, s| !(s.user_id == user_id && session_id(t) == id));
        m.len() != before
    }

    /// Ends all of a user's sessions, except `keep`.
    pub fn revoke_all(&self, user_id: &str, keep: Option<&str>) {
        self.map
            .lock()
            .unwrap()
            .retain(|t, s| s.user_id != user_id || keep == Some(t.as_str()));
    }

    fn challenge(&self, user_id: &str) -> String {
        let token = new_token();
        let mut m = self.challenges.lock().unwrap();
        let now = Instant::now();
        m.retain(|_, c| c.expires > now);
        m.insert(
            token.clone(),
            Challenge {
                user_id: user_id.to_owned(),
                expires: now + CHALLENGE_TTL,
                tries: 0,
            },
        );
        token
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

/// Who is making a request.
#[derive(Clone)]
pub enum Principal {
    /// The machine token: a hub reaching this node, or a script. Full access.
    Token,
    User(User),
    /// An API key: a script with the viewer or operator role, see `apikeys`.
    Key {
        name: String,
        role: Role,
    },
}

impl Principal {
    pub fn role(&self) -> Role {
        match self {
            Principal::Token => Role::Admin,
            Principal::User(u) => u.role,
            Principal::Key { role, .. } => *role,
        }
    }
}

/// The signed-in account of a panel session cookie, if it is live and the account enabled.
pub fn session_user(state: &AppState, jar: &CookieJar) -> Option<User> {
    if !state.cfg.panel.enabled {
        return None;
    }
    let token = jar.get(COOKIE)?;
    let id = state.sessions.user_of(token.value())?;
    state.users.get(&id).filter(|u| !u.disabled)
}

pub fn principal(state: &AppState, headers: &HeaderMap, jar: &CookieJar) -> Option<Principal> {
    if let Some(t) = bearer(headers) {
        if t.starts_with(apikeys::PREFIX) && state.cfg.panel.enabled {
            let (name, role) = state.api_keys.check(t, users::now())?;
            return Some(Principal::Key { name, role });
        }
        return token_matches(t, &state.cfg.agent_token).then_some(Principal::Token);
    }
    session_user(state, jar).map(Principal::User)
}

pub fn is_authorized(state: &AppState, headers: &HeaderMap, jar: &CookieJar) -> bool {
    principal(state, headers, jar).is_some()
}

pub async fn require_auth(State(state): State<AppState>, jar: CookieJar, mut req: Request, next: Next) -> Response {
    let Some(who) = principal(&state, req.headers(), &jar) else {
        return AppError::new(StatusCode::UNAUTHORIZED, "not signed in").into_response();
    };
    if let Some(need) = roles::required(req.method(), req.uri().path())
        && who.role() < need
    {
        return AppError::forbidden(format!(
            "Your role ({}) can't do this. Ask an admin for the {} role.",
            who.role().as_str(),
            need.as_str()
        ))
        .into_response();
    }
    // Accounts and consoles are for people, not for scripts with a limited key.
    if matches!(who, Principal::Key { .. })
        && (roles::required(req.method(), req.uri().path()).is_none() || audit::is_terminal(req.uri().path()))
    {
        return AppError::forbidden("An API key can't do this.").into_response();
    }
    req.extensions_mut().insert(who);
    next.run(req).await
}

#[derive(Deserialize)]
pub struct Login {
    #[serde(default)]
    username: Option<String>,
    password: String,
}

fn user_agent(headers: &HeaderMap) -> String {
    headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_owned()
}

/// `POST /api/auth/login`: user name and password. With two-factor sign-in on, answers
/// `{"two_factor": true, "challenge": "..."}` and the code goes to `/api/auth/login/2fa`.
pub async fn login(State(state): State<AppState>, jar: CookieJar, req: Request) -> Response {
    if state.users.is_empty() {
        return AppError::new(
            StatusCode::CONFLICT,
            "Nexus is not set up yet. Choose a password first.",
        )
        .into_response();
    }
    let ip = security::client_ip(&req);
    if let Some(wait) = state.login_guard.locked(ip) {
        return security::too_many_attempts(wait);
    }
    let headers = req.headers().clone();
    let body = match axum::body::to_bytes(req.into_body(), 64 * 1024).await {
        Ok(b) => b,
        Err(_) => return AppError::bad_request("request too large").into_response(),
    };
    let Ok(Login { username, password }) = serde_json::from_slice::<Login>(&body) else {
        return AppError::bad_request("expected {\"username\": \"...\", \"password\": \"...\"}").into_response();
    };
    // A sign-in without a name (a panel from before accounts) means the only account.
    let user = match username.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(name) => state.users.by_name(name),
        None => state.users.single(),
    };
    let name_given: String = username.unwrap_or_default().chars().take(60).collect();

    let ok = {
        // Argon2 takes tens of milliseconds of CPU on purpose; limit how many run at once.
        let Ok(_slot) = state.login_guard.verify_slots.acquire().await else {
            return AppError::unavailable("shutting down").into_response();
        };
        users::verify_password(user.as_ref().map(|u| u.password_hash.clone()), password).await
    };
    let user = match user {
        Some(u) if ok && !u.disabled => u,
        _ => {
            state.login_guard.failed(ip);
            state.audit.event(Some(&name_given), ip, "login", None, false);
            tracing::warn!(client = ?ip, "failed panel login");
            tokio::time::sleep(Duration::from_millis(1500)).await;
            if let Some(wait) = state.login_guard.locked(ip) {
                return security::too_many_attempts(wait);
            }
            return AppError::new(StatusCode::UNAUTHORIZED, "Wrong user name or password.").into_response();
        }
    };
    if user.totp.is_some() {
        let challenge = state.sessions.challenge(&user.id);
        return Json(json!({ "two_factor": true, "challenge": challenge })).into_response();
    }
    state.login_guard.succeeded(ip);
    finish_login(&state, jar, &headers, ip, &user, "login").await
}

async fn finish_login(
    state: &AppState,
    jar: CookieJar,
    headers: &HeaderMap,
    ip: Option<IpAddr>,
    user: &User,
    action: &str,
) -> Response {
    let id = user.id.clone();
    let _ = state
        .users
        .update(|all| {
            if let Some(u) = all.iter_mut().find(|u| u.id == id) {
                u.last_login = Some(users::now());
            }
            Ok(())
        })
        .await;
    state.audit.event(Some(&user.username), ip, action, None, true);
    tracing::info!(client = ?ip, user = %user.username, "panel login");
    (
        start_session(state, jar, headers, ip, &user.id),
        Json(json!({ "ok": true, "user": PublicUser::from(user) })),
    )
        .into_response()
}

#[derive(Deserialize)]
pub struct SecondFactor {
    challenge: String,
    code: String,
}

/// `POST /api/auth/login/2fa`: the code from the authenticator app, or a recovery code.
pub async fn login_2fa(State(state): State<AppState>, jar: CookieJar, req: Request) -> Response {
    let ip = security::client_ip(&req);
    if let Some(wait) = state.login_guard.locked(ip) {
        return security::too_many_attempts(wait);
    }
    let headers = req.headers().clone();
    let body = match axum::body::to_bytes(req.into_body(), 16 * 1024).await {
        Ok(b) => b,
        Err(_) => return AppError::bad_request("request too large").into_response(),
    };
    let Ok(SecondFactor { challenge, code }) = serde_json::from_slice::<SecondFactor>(&body) else {
        return AppError::bad_request("expected {\"challenge\": \"...\", \"code\": \"...\"}").into_response();
    };
    let user_id = {
        let mut m = state.sessions.challenges.lock().unwrap();
        match m.get_mut(&challenge) {
            Some(c) if c.expires > Instant::now() && c.tries < CHALLENGE_TRIES => {
                c.tries += 1;
                Some(c.user_id.clone())
            }
            Some(_) => {
                m.remove(&challenge);
                None
            }
            None => None,
        }
    };
    let Some(user) = user_id.and_then(|id| state.users.get(&id)).filter(|u| !u.disabled) else {
        return AppError::new(
            StatusCode::UNAUTHORIZED,
            "The sign-in has expired. Enter your password again.",
        )
        .into_response();
    };

    let mut used_recovery = false;
    let ok = if users::is_recovery_shape(&code) {
        let h = users::recovery_hash(&code);
        let id = user.id.clone();
        let found = state
            .users
            .update(move |all| {
                let Some(u) = all.iter_mut().find(|u| u.id == id) else {
                    return Ok(false);
                };
                let before = u.recovery.len();
                u.recovery.retain(|x| !token_matches(x, &h));
                Ok(u.recovery.len() != before)
            })
            .await
            .unwrap_or(false);
        used_recovery = found;
        found
    } else {
        state.users.check_totp(&user, &code)
    };
    if !ok {
        state.login_guard.failed(ip);
        state.audit.event(Some(&user.username), ip, "login.2fa", None, false);
        tokio::time::sleep(Duration::from_millis(1000)).await;
        if let Some(wait) = state.login_guard.locked(ip) {
            return security::too_many_attempts(wait);
        }
        return AppError::new(StatusCode::UNAUTHORIZED, "That code is not right.").into_response();
    }
    state.sessions.challenges.lock().unwrap().remove(&challenge);
    state.login_guard.succeeded(ip);
    let action = if used_recovery { "login.recovery_code" } else { "login" };
    finish_login(&state, jar, &headers, ip, &user, action).await
}

/// True when an HTTPS reverse proxy in front of Nexus says the browser connected over HTTPS.
pub fn forwarded_https(headers: &HeaderMap) -> bool {
    headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("https"))
}

/// Creates a panel session for `user_id` and adds its cookie. Marked Secure with
/// `secure_cookies` or behind an HTTPS reverse proxy.
pub fn start_session(
    state: &AppState,
    jar: CookieJar,
    headers: &HeaderMap,
    ip: Option<IpAddr>,
    user_id: &str,
) -> CookieJar {
    let ttl = Duration::from_secs(state.cfg.panel.session_hours * 3600);
    let token = state.sessions.create(user_id, ttl, ip, &user_agent(headers));
    let cookie = Cookie::build((COOKIE, token))
        .http_only(true)
        .same_site(SameSite::Strict)
        .secure(state.cfg.panel.secure_cookies || forwarded_https(headers))
        .path("/")
        .max_age(time_dur(ttl))
        .build();
    jar.add(cookie)
}

fn time_dur(d: Duration) -> time::Duration {
    time::Duration::seconds(d.as_secs() as i64)
}

pub async fn logout(State(state): State<AppState>, jar: CookieJar, req: Request) -> Response {
    if let Some(c) = jar.get(COOKIE) {
        if let Some(u) = session_user(&state, &jar) {
            state
                .audit
                .event(Some(&u.username), security::client_ip(&req), "logout", None, true);
        }
        state.sessions.remove(c.value());
    }
    (
        jar.remove(Cookie::build(COOKIE).path("/").build()),
        Json(json!({ "ok": true })),
    )
        .into_response()
}

pub async fn me(State(state): State<AppState>, headers: HeaderMap, jar: CookieJar) -> Json<serde_json::Value> {
    match principal(&state, &headers, &jar) {
        Some(Principal::User(u)) => Json(json!({ "authenticated": true, "user": PublicUser::from(&u) })),
        Some(_) => Json(json!({ "authenticated": true, "user": null })),
        None => Json(json!({ "authenticated": false })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sessions_survive_an_update_restart_only() {
        let dir = std::env::temp_dir().join(format!("nexus-handover-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let s = Sessions::default();
        let t = s.create("u1", Duration::from_secs(3600), None, "test");
        s.handover(&dir);
        let next = Sessions::take_over(&dir);
        assert_eq!(next.user_of(&t).as_deref(), Some("u1"));
        // Read once: a second start gets nothing.
        assert!(!dir.join(HANDOVER).exists());
        assert!(Sessions::take_over(&dir).user_of(&t).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn token_comparison() {
        assert!(token_matches("abc", "abc"));
        assert!(!token_matches("abc", "abd"));
        assert!(!token_matches("ab", "abc"));
    }

    #[test]
    fn sessions_expire_and_revoke() {
        let s = Sessions::default();
        let t = s.create("u1", Duration::from_secs(60), None, "test");
        assert_eq!(s.user_of(&t).as_deref(), Some("u1"));
        s.remove(&t);
        assert!(s.user_of(&t).is_none());
        let short = s.create("u1", Duration::ZERO, None, "");
        assert!(s.user_of(&short).is_none());
    }

    #[test]
    fn sessions_per_user() {
        let s = Sessions::default();
        let a = s.create("anna", Duration::from_secs(60), None, "Firefox");
        let a2 = s.create("anna", Duration::from_secs(60), None, "Phone");
        let b = s.create("ben", Duration::from_secs(60), None, "");
        let list = s.list("anna", Some(&a));
        assert_eq!(list.len(), 2);
        assert_eq!(list.iter().filter(|x| x.current).count(), 1);
        assert!(!s.revoke("ben", &session_id(&a)), "only your own");
        assert!(s.revoke("anna", &session_id(&a2)));
        assert_eq!(s.count("anna"), 1);
        s.revoke_all("anna", Some(&a));
        assert!(s.user_of(&a).is_some());
        s.revoke_all("anna", None);
        assert!(s.user_of(&a).is_none());
        assert!(s.user_of(&b).is_some());
    }
}
