//! First run of a hub: the panel password is chosen in the browser instead of in nexus.toml.
//!
//! A fresh hub has no password. Until one is set, anyone who can reach the panel could claim it,
//! so setting it needs a one-time setup code that only someone with access to the machine can
//! read: it is printed to the service log and written to `data_dir/setup-code` (mode 0600).
//! Once the password is set the code is deleted and this endpoint refuses further changes.
//!
//! The password becomes the first admin account (see users.rs). A `panel.password_hash` in
//! nexus.toml, or a password set here before accounts existed, is moved to an account named
//! `admin` on the first start and skips all of this.

use std::{
    path::PathBuf,
    sync::atomic::{AtomicU32, Ordering},
    time::Duration,
};

use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use axum_extra::extract::cookie::CookieJar;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::{Mutex, RwLock};

use crate::{
    AppState,
    accounts::ClientIp,
    auth,
    error::{AppError, AppResult},
    users,
};

/// Wrong codes allowed before setup locks until the next restart.
const MAX_FAILED_CODES: u32 = 10;

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
struct Stored {
    /// Only read, to move it to the first account; users.json has passwords now.
    #[serde(default, skip_serializing)]
    password_hash: Option<String>,
    /// The setup guide was finished or hidden.
    #[serde(default)]
    guide_done: bool,
}

pub struct Setup {
    path: PathBuf,
    code_path: PathBuf,
    password_in_config: bool,
    stored: RwLock<Stored>,
    code: Mutex<Option<String>>,
    failed: AtomicU32,
}

impl Setup {
    /// Loads `data_dir/panel.json` and, for a hub without accounts, creates a setup code.
    pub fn load(
        data_dir: &std::path::Path,
        panel_enabled: bool,
        has_users: bool,
        password_in_config: bool,
    ) -> anyhow::Result<Self> {
        let path = data_dir.join("panel.json");
        let code_path = data_dir.join("setup-code");
        let mut stored = read_stored(&path)?;
        if has_users && stored.password_hash.is_some() {
            // Moved to users.json; don't keep a second copy.
            stored.password_hash = None;
            write_private(&path, &serde_json::to_vec_pretty(&stored)?)?;
        }
        let needs = panel_enabled && !has_users;
        let code = if needs {
            let code = new_code();
            write_private(&code_path, format!("{code}\n").as_bytes())?;
            tracing::warn!(
                "First-run setup: open the panel in your browser and enter setup code {code} \
                 (also in {})",
                code_path.display()
            );
            Some(code)
        } else {
            let _ = std::fs::remove_file(&code_path);
            None
        };
        Ok(Self {
            path,
            code_path,
            password_in_config,
            stored: RwLock::new(stored),
            code: Mutex::new(code),
            failed: AtomicU32::new(0),
        })
    }

    async fn save(&self, s: &Stored) -> anyhow::Result<()> {
        let bytes = serde_json::to_vec_pretty(s)?;
        let path = self.path.clone();
        tokio::task::spawn_blocking(move || write_private(&path, &bytes)).await??;
        Ok(())
    }
}

fn read_stored(path: &std::path::Path) -> anyhow::Result<Stored> {
    match std::fs::read_to_string(path) {
        Ok(s) => Ok(serde_json::from_str(&s)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Stored::default()),
        Err(e) => Err(e.into()),
    }
}

/// The single panel password from before accounts: nexus.toml first, then the one set in the
/// browser. Becomes the first admin.
pub fn legacy_password_hash(data_dir: &std::path::Path, config_hash: Option<String>) -> Option<String> {
    config_hash.or_else(|| read_stored(&data_dir.join("panel.json")).ok()?.password_hash)
}

/// 16 characters from an alphabet without look-alikes (0/O, 1/I/L), shown as four groups.
/// That is 80 bits: guessing is hopeless even before the attempt limit.
fn new_code() -> String {
    const ALPHABET: &[u8] = b"23456789ABCDEFGHJKMNPQRSTUVWXYZ";
    let mut bytes = [0u8; 16];
    rand::fill(&mut bytes);
    let chars: Vec<char> = bytes
        .iter()
        .map(|b| ALPHABET[*b as usize % ALPHABET.len()] as char)
        .collect();
    chars
        .chunks(4)
        .map(|c| c.iter().collect::<String>())
        .collect::<Vec<_>>()
        .join("-")
}

fn normalize_code(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

/// Writes atomically, readable by the owner only.
pub fn write_private(path: &std::path::Path, bytes: &[u8]) -> anyhow::Result<()> {
    use std::io::Write;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(&tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// `GET /api/setup`: public, so the panel knows whether to show the setup page.
/// Says nothing beyond that until signed in.
pub async fn status(State(state): State<AppState>, headers: HeaderMap, jar: CookieJar) -> Json<serde_json::Value> {
    let needs_password = state.users.is_empty();
    if !auth::is_authorized(&state, &headers, &jar) {
        return Json(json!({ "needs_password": needs_password }));
    }
    let s = state.setup.stored.read().await;
    Json(json!({
        "needs_password": needs_password,
        "guide_done": s.guide_done,
        "password_in_config": state.setup.password_in_config,
        "secure_cookies": state.cfg.panel.secure_cookies,
        "discovery": state.cfg.discovery.enabled,
        "features": state.cfg.features,
        "local_name": crate::discovery::local_name::current(),
    }))
}

#[derive(Deserialize)]
pub struct SetPassword {
    code: String,
    /// Name of the first admin account; `admin` if not given.
    #[serde(default)]
    username: Option<String>,
    password: String,
    /// The panel's language, which messages are then written in too.
    #[serde(default)]
    language: Option<String>,
}

/// `POST /api/setup/password`: creates the first admin account and signs in.
pub async fn set_password(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    jar: CookieJar,
    Json(body): Json<SetPassword>,
) -> Response {
    match set_password_inner(&state, body, ip).await {
        Ok(user_id) => (
            auth::start_session(&state, jar, &headers, ip, &user_id),
            Json(json!({ "ok": true })),
        )
            .into_response(),
        Err(e) => e.into_response(),
    }
}

async fn set_password_inner(state: &AppState, body: SetPassword, ip: Option<std::net::IpAddr>) -> AppResult<String> {
    let setup = &state.setup;
    // Held for the whole attempt, including the delay after a wrong code, so guesses can't
    // run in parallel.
    let mut code = setup.code.lock().await;
    if !state.users.is_empty() {
        return Err(AppError::new(
            StatusCode::CONFLICT,
            "The panel password is already set. Sign in instead.",
        ));
    }
    let Some(expected) = code.clone() else {
        return Err(AppError::new(
            StatusCode::CONFLICT,
            "Setup is not available. Restart Nexus to get a new setup code.",
        ));
    };
    if setup.failed.load(Ordering::SeqCst) >= MAX_FAILED_CODES {
        return Err(AppError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "Too many wrong setup codes. Restart Nexus (sudo systemctl restart nexus) to get a new one.",
        ));
    }
    if !auth::token_matches(&normalize_code(&body.code), &normalize_code(&expected)) {
        setup.failed.fetch_add(1, Ordering::SeqCst);
        tracing::warn!("wrong setup code entered");
        tokio::time::sleep(Duration::from_millis(1500)).await;
        return Err(AppError::new(StatusCode::UNAUTHORIZED, "That setup code is not right."));
    }
    let username = body
        .username
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("admin")
        .to_owned();
    if !users::valid_username(&username) {
        return Err(AppError::bad_request(
            "Use 1 to 40 letters, digits, dots, dashes, underscores or @ for the user name.",
        ));
    }
    users::check_password_rules(&body.password).map_err(AppError::bad_request)?;
    let hash = users::hash_password(body.password).await?;
    let user = users::User {
        id: users::new_id(),
        username: username.clone(),
        role: users::Role::Admin,
        password_hash: hash,
        totp: None,
        recovery: vec![],
        disabled: false,
        created: users::now(),
        last_login: Some(users::now()),
    };
    let id = user.id.clone();
    state
        .users
        .update(move |all| {
            if !all.is_empty() {
                return Err(AppError::new(
                    StatusCode::CONFLICT,
                    "Nexus is already set up. Sign in instead.",
                ));
            }
            all.push(user);
            Ok(())
        })
        .await?;
    *code = None;
    if let Some(l) = &body.language
        && let Err(e) = crate::monitor::api::store_language(state, l).await
    {
        tracing::warn!("message language not saved: {}", e.1);
    }
    let _ = tokio::fs::remove_file(&setup.code_path).await;
    state
        .audit
        .event(Some(&username), ip, "setup.admin_created", Some(&username), true);
    tracing::info!(user = %username, "first admin account created through first-run setup");
    Ok(id)
}

#[derive(Deserialize)]
pub struct Guide {
    done: bool,
}

/// `POST /api/setup/guide`: marks the setup guide finished or brings it back. Needs sign-in.
pub async fn set_guide(State(state): State<AppState>, Json(body): Json<Guide>) -> AppResult<Json<serde_json::Value>> {
    let mut stored = state.setup.stored.write().await;
    let mut next = stored.clone();
    next.guide_done = body.done;
    state.setup.save(&next).await?;
    *stored = next;
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp() -> PathBuf {
        let d = std::env::temp_dir().join(format!("nexus-setup-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn code_shape_and_normalizing() {
        let c = new_code();
        assert_eq!(c.len(), 19);
        assert_eq!(c.matches('-').count(), 3);
        assert!(!c.contains(['0', 'O', '1', 'I', 'L']));
        assert_eq!(normalize_code(" abcd-efgh "), "ABCDEFGH");
    }

    #[tokio::test]
    async fn fresh_hub_writes_code() {
        let d = tmp();
        let s = Setup::load(&d, true, false, false).unwrap();
        let on_disk = std::fs::read_to_string(d.join("setup-code")).unwrap();
        assert_eq!(on_disk.trim(), s.code.lock().await.clone().unwrap());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(d.join("setup-code")).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[tokio::test]
    async fn hub_with_accounts_has_no_code() {
        let d = tmp();
        let s = Setup::load(&d, true, true, false).unwrap();
        assert!(s.code.lock().await.is_none());
        assert!(!d.join("setup-code").exists());
    }

    #[test]
    fn old_password_moves_out_of_panel_json() {
        let d = tmp();
        std::fs::write(d.join("panel.json"), r#"{"password_hash":"h","guide_done":true}"#).unwrap();
        assert_eq!(legacy_password_hash(&d, None).as_deref(), Some("h"));
        assert_eq!(legacy_password_hash(&d, Some("cfg".into())).as_deref(), Some("cfg"));
        let users = crate::users::Users::load(&d, legacy_password_hash(&d, None)).unwrap();
        let s = Setup::load(&d, true, !users.is_empty(), false).unwrap();
        assert!(s.code.try_lock().unwrap().is_none());
        let json = std::fs::read_to_string(d.join("panel.json")).unwrap();
        assert!(!json.contains("password_hash"), "{json}");
        assert!(json.contains("guide_done"));
        assert_eq!(users.by_name("admin").unwrap().password_hash, "h");
    }

    #[tokio::test]
    async fn agent_only_node_has_no_setup() {
        let d = tmp();
        let s = Setup::load(&d, false, false, false).unwrap();
        assert!(s.code.lock().await.is_none());
    }
}
