//! Your own account (`/api/account/...`: password, two-factor sign-in, signed-in devices) and,
//! for admins, everyone's (`/api/users/...`).

use std::{convert::Infallible, net::IpAddr, net::SocketAddr, time::Duration};

use axum::{
    Extension, Json,
    extract::{ConnectInfo, FromRequestParts, Path, State},
    http::{StatusCode, request::Parts},
};
use axum_extra::extract::cookie::CookieJar;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    AppState,
    auth::{self, Principal},
    error::{AppError, AppResult},
    security,
    users::{self, PublicUser, Role, User},
};

/// The client's address, when the connection carries one.
pub struct ClientIp(pub Option<IpAddr>);

impl<S: Send + Sync> FromRequestParts<S> for ClientIp {
    type Rejection = Infallible;
    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Infallible> {
        Ok(ClientIp(
            parts
                .extensions
                .get::<ConnectInfo<SocketAddr>>()
                .map(|c| security::canonical(c.0.ip())),
        ))
    }
}

pub fn me(who: &Principal) -> AppResult<User> {
    match who {
        Principal::User(u) => Ok(u.clone()),
        _ => Err(AppError::bad_request("Sign in with an account for this.")),
    }
}

/// Asks for the password again before a change to how someone signs in. Wrong guesses count
/// toward the same lockout as the sign-in page.
async fn confirm_password(state: &AppState, ip: Option<IpAddr>, user: &User, pw: String) -> AppResult<()> {
    if let Some(wait) = state.login_guard.locked(ip) {
        return Err(AppError::new(
            StatusCode::TOO_MANY_REQUESTS,
            format!(
                "Too many wrong passwords. Try again in {} minute(s).",
                wait.div_ceil(60)
            ),
        ));
    }
    let ok = {
        let _slot = state
            .login_guard
            .verify_slots
            .acquire()
            .await
            .map_err(|_| AppError::unavailable("shutting down"))?;
        users::verify_password(Some(user.password_hash.clone()), pw).await
    };
    if !ok {
        state.login_guard.failed(ip);
        tokio::time::sleep(Duration::from_millis(1000)).await;
        return Err(AppError::new(StatusCode::UNAUTHORIZED, "Wrong password."));
    }
    Ok(())
}

fn not_found() -> AppError {
    AppError::not_found("No such account.")
}

// ---- own account ----

/// `GET /api/account`: who you are and where you are signed in.
pub async fn get(
    State(state): State<AppState>,
    Extension(who): Extension<Principal>,
    jar: CookieJar,
) -> AppResult<Json<Value>> {
    let u = me(&who)?;
    let current = jar.get(auth::COOKIE).map(|c| c.value().to_owned());
    Ok(Json(json!({
        "user": PublicUser::from(&u),
        "sessions": state.sessions.list(&u.id, current.as_deref()),
    })))
}

#[derive(Deserialize)]
pub struct ChangePassword {
    current: String,
    new: String,
}

/// `POST /api/account/password`: also signs out your other devices.
pub async fn change_password(
    State(state): State<AppState>,
    Extension(who): Extension<Principal>,
    ClientIp(ip): ClientIp,
    jar: CookieJar,
    Json(b): Json<ChangePassword>,
) -> AppResult<Json<Value>> {
    let u = me(&who)?;
    users::check_password_rules(&b.new).map_err(AppError::bad_request)?;
    confirm_password(&state, ip, &u, b.current).await?;
    let hash = users::hash_password(b.new).await?;
    let id = u.id.clone();
    state
        .users
        .update(move |all| {
            let x = all.iter_mut().find(|x| x.id == id).ok_or_else(not_found)?;
            x.password_hash = hash;
            Ok(())
        })
        .await?;
    let keep = jar.get(auth::COOKIE).map(|c| c.value().to_owned());
    state.sessions.revoke_all(&u.id, keep.as_deref());
    state.audit.event(Some(&u.username), ip, "password.change", None, true);
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct PasswordOnly {
    password: String,
}

/// `POST /api/account/2fa/setup`: a new secret to scan. Not active until confirmed.
pub async fn two_factor_setup(
    State(state): State<AppState>,
    Extension(who): Extension<Principal>,
    ClientIp(ip): ClientIp,
    Json(b): Json<PasswordOnly>,
) -> AppResult<Json<Value>> {
    let u = me(&who)?;
    confirm_password(&state, ip, &u, b.password).await?;
    let secret = state.users.start_enroll(&u.id);
    let issuer = format!("Nexus {}", state.cfg.display_name());
    let uri = users::otpauth_uri(issuer.trim(), &u.username, &secret);
    Ok(Json(json!({ "secret": secret, "uri": uri, "qr": users::qr_svg(&uri) })))
}

#[derive(Deserialize)]
pub struct Code {
    code: String,
}

/// `POST /api/account/2fa/enable`: the first code from the app turns 2FA on. Answers with the
/// recovery codes, shown this once.
pub async fn two_factor_enable(
    State(state): State<AppState>,
    Extension(who): Extension<Principal>,
    ClientIp(ip): ClientIp,
    jar: CookieJar,
    Json(b): Json<Code>,
) -> AppResult<Json<Value>> {
    let u = me(&who)?;
    let Some(secret) = state.users.take_enroll(&u.id, &b.code) else {
        return Err(AppError::bad_request(
            "That code is not right. Check the time on your phone, or start again.",
        ));
    };
    let (plain, hashes) = users::new_recovery_codes();
    let id = u.id.clone();
    state
        .users
        .update(move |all| {
            let x = all.iter_mut().find(|x| x.id == id).ok_or_else(not_found)?;
            x.totp = Some(secret);
            x.recovery = hashes;
            Ok(())
        })
        .await?;
    // Sessions opened with the password alone end, except this one.
    let keep = jar.get(auth::COOKIE).map(|c| c.value().to_owned());
    state.sessions.revoke_all(&u.id, keep.as_deref());
    state.audit.event(Some(&u.username), ip, "2fa.enable", None, true);
    Ok(Json(json!({ "recovery_codes": plain })))
}

/// `POST /api/account/2fa/disable`
pub async fn two_factor_disable(
    State(state): State<AppState>,
    Extension(who): Extension<Principal>,
    ClientIp(ip): ClientIp,
    Json(b): Json<PasswordOnly>,
) -> AppResult<Json<Value>> {
    let u = me(&who)?;
    confirm_password(&state, ip, &u, b.password).await?;
    let id = u.id.clone();
    state
        .users
        .update(move |all| {
            let x = all.iter_mut().find(|x| x.id == id).ok_or_else(not_found)?;
            x.totp = None;
            x.recovery.clear();
            Ok(())
        })
        .await?;
    state.audit.event(Some(&u.username), ip, "2fa.disable", None, true);
    Ok(Json(json!({ "ok": true })))
}

/// `POST /api/account/2fa/recovery`: new recovery codes; the old ones stop working.
pub async fn new_recovery_codes(
    State(state): State<AppState>,
    Extension(who): Extension<Principal>,
    ClientIp(ip): ClientIp,
    Json(b): Json<PasswordOnly>,
) -> AppResult<Json<Value>> {
    let u = me(&who)?;
    if u.totp.is_none() {
        return Err(AppError::bad_request("Turn on two-factor sign-in first."));
    }
    confirm_password(&state, ip, &u, b.password).await?;
    let (plain, hashes) = users::new_recovery_codes();
    let id = u.id.clone();
    state
        .users
        .update(move |all| {
            let x = all.iter_mut().find(|x| x.id == id).ok_or_else(not_found)?;
            x.recovery = hashes;
            Ok(())
        })
        .await?;
    state
        .audit
        .event(Some(&u.username), ip, "2fa.recovery_codes", None, true);
    Ok(Json(json!({ "recovery_codes": plain })))
}

/// `DELETE /api/account/sessions/{id}`: signs out one of your devices.
pub async fn revoke_session(
    State(state): State<AppState>,
    Extension(who): Extension<Principal>,
    ClientIp(ip): ClientIp,
    Path(sid): Path<String>,
) -> AppResult<Json<Value>> {
    let u = me(&who)?;
    if !state.sessions.revoke(&u.id, &sid) {
        return Err(AppError::not_found("That session has already ended."));
    }
    state.audit.event(Some(&u.username), ip, "session.revoke", None, true);
    Ok(Json(json!({ "ok": true })))
}

/// `POST /api/account/sessions/revoke-others`
pub async fn revoke_other_sessions(
    State(state): State<AppState>,
    Extension(who): Extension<Principal>,
    ClientIp(ip): ClientIp,
    jar: CookieJar,
) -> AppResult<Json<Value>> {
    let u = me(&who)?;
    let keep = jar.get(auth::COOKIE).map(|c| c.value().to_owned());
    state.sessions.revoke_all(&u.id, keep.as_deref());
    state
        .audit
        .event(Some(&u.username), ip, "session.revoke_others", None, true);
    Ok(Json(json!({ "ok": true })))
}

// ---- admins: everyone's accounts ----

pub fn actor(who: &Principal) -> String {
    match who {
        Principal::User(u) => u.username.clone(),
        Principal::Key { name, .. } => format!("key:{name}"),
        Principal::Token => "token".into(),
    }
}

/// `GET /api/users`
pub async fn list(State(state): State<AppState>) -> Json<Value> {
    let users: Vec<Value> = state
        .users
        .list()
        .iter()
        .map(|u| {
            let mut v = serde_json::to_value(PublicUser::from(u)).unwrap_or_default();
            v["sessions"] = json!(state.sessions.count(&u.id));
            v
        })
        .collect();
    Json(json!({ "users": users }))
}

#[derive(Deserialize)]
pub struct NewUser {
    username: String,
    password: String,
    role: Role,
}

/// `POST /api/users`
pub async fn create(
    State(state): State<AppState>,
    Extension(who): Extension<Principal>,
    ClientIp(ip): ClientIp,
    Json(b): Json<NewUser>,
) -> AppResult<Json<Value>> {
    let name = b.username.trim().to_owned();
    if !users::valid_username(&name) {
        return Err(AppError::bad_request(
            "Use 1 to 40 letters, digits, dots, dashes, underscores or @ for the user name.",
        ));
    }
    users::check_password_rules(&b.password).map_err(AppError::bad_request)?;
    let hash = users::hash_password(b.password).await?;
    let user = User {
        id: users::new_id(),
        username: name.clone(),
        role: b.role,
        password_hash: hash,
        totp: None,
        recovery: vec![],
        disabled: false,
        created: users::now(),
        last_login: None,
    };
    let public = PublicUser::from(&user);
    state
        .users
        .update(move |all| {
            if all.iter().any(|u| u.username.eq_ignore_ascii_case(&name)) {
                return Err(AppError::new(StatusCode::CONFLICT, "That user name is taken."));
            }
            all.push(user);
            Ok(())
        })
        .await?;
    state.audit.event(
        Some(&actor(&who)),
        ip,
        "user.create",
        Some(&format!("{} ({})", public.username, public.role.as_str())),
        true,
    );
    Ok(Json(json!({ "user": public })))
}

#[derive(Deserialize)]
pub struct EditUser {
    role: Option<Role>,
    disabled: Option<bool>,
    password: Option<String>,
}

/// True when `all` still has an admin who can sign in.
fn has_active_admin(all: &[User]) -> bool {
    all.iter().any(|u| u.role == Role::Admin && !u.disabled)
}

/// `PUT /api/users/{id}`: role, disabled, or a new password. A new password or disabling
/// signs the person out everywhere.
pub async fn edit(
    State(state): State<AppState>,
    Extension(who): Extension<Principal>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
    Json(b): Json<EditUser>,
) -> AppResult<Json<Value>> {
    if let Some(pw) = &b.password {
        users::check_password_rules(pw).map_err(AppError::bad_request)?;
    }
    let hash = match b.password {
        Some(pw) => Some(users::hash_password(pw).await?),
        None => None,
    };
    let new_pw = hash.is_some();
    let (role, disabled) = (b.role, b.disabled);
    let uid = id.clone();
    let user = state
        .users
        .update(move |all| {
            let x = all.iter_mut().find(|x| x.id == uid).ok_or_else(not_found)?;
            if let Some(r) = role {
                x.role = r;
            }
            if let Some(d) = disabled {
                x.disabled = d;
            }
            if let Some(h) = hash {
                x.password_hash = h;
            }
            let out = x.clone();
            if !has_active_admin(all) {
                return Err(AppError::new(
                    StatusCode::CONFLICT,
                    "Nexus needs at least one admin who can sign in.",
                ));
            }
            Ok(out)
        })
        .await?;
    if new_pw || user.disabled {
        state.sessions.revoke_all(&user.id, None);
    }
    let mut what = vec![];
    if let Some(r) = role {
        what.push(format!("role {}", r.as_str()));
    }
    if let Some(d) = disabled {
        what.push(if d { "disabled".into() } else { "enabled".into() });
    }
    if new_pw {
        what.push("new password".into());
    }
    state.audit.event(
        Some(&actor(&who)),
        ip,
        "user.update",
        Some(&format!("{}: {}", user.username, what.join(", "))),
        true,
    );
    Ok(Json(json!({ "user": PublicUser::from(&user) })))
}

/// `DELETE /api/users/{id}`
pub async fn remove(
    State(state): State<AppState>,
    Extension(who): Extension<Principal>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    if let Principal::User(me) = &who
        && me.id == id
    {
        return Err(AppError::bad_request("You can't delete your own account."));
    }
    let uid = id.clone();
    let gone = state
        .users
        .update(move |all| {
            let i = all.iter().position(|x| x.id == uid).ok_or_else(not_found)?;
            let gone = all.remove(i);
            if !has_active_admin(all) {
                return Err(AppError::new(
                    StatusCode::CONFLICT,
                    "Nexus needs at least one admin who can sign in.",
                ));
            }
            Ok(gone)
        })
        .await?;
    state.sessions.revoke_all(&gone.id, None);
    state
        .audit
        .event(Some(&actor(&who)), ip, "user.delete", Some(&gone.username), true);
    Ok(Json(json!({ "ok": true })))
}

/// `POST /api/users/{id}/reset-2fa`: for someone who lost their phone and recovery codes.
pub async fn reset_two_factor(
    State(state): State<AppState>,
    Extension(who): Extension<Principal>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    let uid = id.clone();
    let user = state
        .users
        .update(move |all| {
            let x = all.iter_mut().find(|x| x.id == uid).ok_or_else(not_found)?;
            x.totp = None;
            x.recovery.clear();
            Ok(x.clone())
        })
        .await?;
    state.sessions.revoke_all(&user.id, None);
    state
        .audit
        .event(Some(&actor(&who)), ip, "user.reset_2fa", Some(&user.username), true);
    Ok(Json(json!({ "ok": true })))
}

/// `POST /api/users/{id}/sign-out`: ends all of someone's sessions.
pub async fn sign_out(
    State(state): State<AppState>,
    Extension(who): Extension<Principal>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    let user = state.users.get(&id).ok_or_else(not_found)?;
    state.sessions.revoke_all(&user.id, None);
    state
        .audit
        .event(Some(&actor(&who)), ip, "user.sign_out", Some(&user.username), true);
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u(name: &str, role: Role, disabled: bool) -> User {
        User {
            id: name.into(),
            username: name.into(),
            role,
            password_hash: String::new(),
            totp: None,
            recovery: vec![],
            disabled,
            created: 0,
            last_login: None,
        }
    }

    #[test]
    fn last_admin_rule() {
        assert!(has_active_admin(&[
            u("a", Role::Admin, false),
            u("b", Role::Viewer, false)
        ]));
        assert!(!has_active_admin(&[
            u("a", Role::Admin, true),
            u("b", Role::Operator, false)
        ]));
        assert!(!has_active_admin(&[]));
    }
}
