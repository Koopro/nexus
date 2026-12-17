//! First run of a hub: the panel password is chosen in the browser instead of in nexus.toml.
//!
//! A fresh hub has no password. Until one is set, anyone who can reach the panel could claim it,
//! so setting it needs a one-time setup code that only someone with access to the machine can
//! read: it is printed to the service log and written to `data_dir/setup-code` (mode 0600).
//! Once the password is set the code is deleted and this endpoint refuses further changes.
//!
//! A `panel.password_hash` in nexus.toml always wins and skips all of this.

use std::{
    path::PathBuf,
    sync::atomic::{AtomicU32, Ordering},
    time::Duration,
};

use argon2::{Argon2, PasswordHasher};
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
    AppState, auth,
    error::{AppError, AppResult},
};

/// Wrong codes allowed before setup locks until the next restart.
const MAX_FAILED_CODES: u32 = 10;
pub const MIN_PASSWORD: usize = 10;
const MAX_PASSWORD: usize = 1024;

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
struct Stored {
    password_hash: Option<String>,
    /// The setup guide was finished or hidden.
    #[serde(default)]
    guide_done: bool,
}

pub struct Setup {
    path: PathBuf,
    code_path: PathBuf,
    config_hash: Option<String>,
    stored: RwLock<Stored>,
    code: Mutex<Option<String>>,
    failed: AtomicU32,
}

impl Setup {
    /// Loads `data_dir/panel.json` and, for a hub without a password, creates a setup code.
    pub fn load(data_dir: &std::path::Path, panel_enabled: bool, config_hash: Option<String>) -> anyhow::Result<Self> {
        let path = data_dir.join("panel.json");
        let code_path = data_dir.join("setup-code");
        let stored: Stored = match std::fs::read_to_string(&path) {
            Ok(s) => serde_json::from_str(&s)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Stored::default(),
            Err(e) => return Err(e.into()),
        };
        let needs = panel_enabled && config_hash.is_none() && stored.password_hash.is_none();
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
            config_hash,
            stored: RwLock::new(stored),
            code: Mutex::new(code),
            failed: AtomicU32::new(0),
        })
    }

    /// The panel password hash: nexus.toml first, then the one set in the browser.
    pub async fn password_hash(&self) -> Option<String> {
        match &self.config_hash {
            Some(h) => Some(h.clone()),
            None => self.stored.read().await.password_hash.clone(),
        }
    }

    pub async fn needs_password(&self) -> bool {
        self.password_hash().await.is_none()
    }

    async fn save(&self, s: &Stored) -> anyhow::Result<()> {
        let bytes = serde_json::to_vec_pretty(s)?;
        let path = self.path.clone();
        tokio::task::spawn_blocking(move || write_private(&path, &bytes)).await??;
        Ok(())
    }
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
    let needs_password = state.setup.needs_password().await;
    if !auth::is_authorized(&state, &headers, &jar) {
        return Json(json!({ "needs_password": needs_password }));
    }
    let s = state.setup.stored.read().await;
    Json(json!({
        "needs_password": needs_password,
        "guide_done": s.guide_done,
        "password_in_config": state.setup.config_hash.is_some(),
        "secure_cookies": state.cfg.panel.secure_cookies,
        "discovery": state.cfg.discovery.enabled,
        "features": state.cfg.features,
    }))
}

#[derive(Deserialize)]
pub struct SetPassword {
    code: String,
    password: String,
}

/// `POST /api/setup/password`: sets the first panel password and signs in.
pub async fn set_password(
    State(state): State<AppState>,
    headers: HeaderMap,
    jar: CookieJar,
    Json(body): Json<SetPassword>,
) -> Response {
    match set_password_inner(&state, body).await {
        Ok(()) => (
            auth::start_session(&state, jar, auth::forwarded_https(&headers)),
            Json(json!({ "ok": true })),
        )
            .into_response(),
        Err(e) => e.into_response(),
    }
}

async fn set_password_inner(state: &AppState, body: SetPassword) -> AppResult<()> {
    let setup = &state.setup;
    // Held for the whole attempt, including the delay after a wrong code, so guesses can't
    // run in parallel.
    let mut code = setup.code.lock().await;
    if !setup.needs_password().await {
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
    let len = body.password.chars().count();
    if len < MIN_PASSWORD {
        return Err(AppError::bad_request(format!(
            "Use at least {MIN_PASSWORD} characters."
        )));
    }
    if body.password.len() > MAX_PASSWORD {
        return Err(AppError::bad_request("That password is too long."));
    }

    let pw = body.password;
    let hash = tokio::task::spawn_blocking(move || {
        Argon2::default()
            .hash_password(pw.as_bytes())
            .map(|h| h.to_string())
            .map_err(|e| anyhow::anyhow!("hashing failed: {e}"))
    })
    .await
    .map_err(anyhow::Error::from)??;

    let mut stored = setup.stored.write().await;
    let mut next = stored.clone();
    next.password_hash = Some(hash);
    setup.save(&next).await?;
    *stored = next;
    *code = None;
    let _ = tokio::fs::remove_file(&setup.code_path).await;
    tracing::info!("panel password set through first-run setup");
    Ok(())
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
    async fn fresh_hub_needs_password_and_writes_code() {
        let d = tmp();
        let s = Setup::load(&d, true, None).unwrap();
        assert!(s.needs_password().await);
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
    async fn config_hash_wins_and_no_code() {
        let d = tmp();
        let s = Setup::load(&d, true, Some("$argon2id$x".into())).unwrap();
        assert!(!s.needs_password().await);
        assert!(s.code.lock().await.is_none());
        assert!(!d.join("setup-code").exists());
    }

    #[tokio::test]
    async fn stored_password_survives_restart() {
        let d = tmp();
        let s = Setup::load(&d, true, None).unwrap();
        s.save(&Stored {
            password_hash: Some("h".into()),
            guide_done: true,
        })
        .await
        .unwrap();
        let again = Setup::load(&d, true, None).unwrap();
        assert_eq!(again.password_hash().await.as_deref(), Some("h"));
        assert!(!d.join("setup-code").exists());
    }

    #[tokio::test]
    async fn agent_only_node_has_no_setup() {
        let d = tmp();
        let s = Setup::load(&d, false, None).unwrap();
        assert!(s.code.lock().await.is_none());
    }
}
