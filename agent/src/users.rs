//! Panel accounts: several people, each with a role, an optional second factor (TOTP) and
//! one-time recovery codes. Stored in `data_dir/users.json` (mode 0600).
//!
//! A hub that had one panel password before (in nexus.toml or set during first-run setup)
//! gets that password as the first admin account, named `admin`.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Mutex, RwLock},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier};
use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use sha1::Sha1;
use sha2::{Digest, Sha256};

use crate::setup::write_private;

pub const MIN_PASSWORD: usize = 10;
pub const MAX_PASSWORD: usize = 1024;
const RECOVERY_CODES: usize = 10;
/// How long a scanned-but-not-confirmed 2FA secret stays usable.
const ENROLL_TTL: Duration = Duration::from_secs(15 * 60);

/// What someone may do. Each role can do everything the roles below it can.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// Looks at everything, changes nothing.
    Viewer,
    /// Runs things: containers, stacks, monitors, power, consoles in containers.
    Operator,
    /// Also manages accounts, machines, credentials and the host shell.
    Admin,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Viewer => "viewer",
            Role::Operator => "operator",
            Role::Admin => "admin",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct User {
    pub id: String,
    pub username: String,
    pub role: Role,
    pub password_hash: String,
    /// Base32 TOTP secret once two-factor sign-in is on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub totp: Option<String>,
    /// SHA-256 of each unused recovery code.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recovery: Vec<String>,
    #[serde(default)]
    pub disabled: bool,
    #[serde(default)]
    pub created: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_login: Option<u64>,
}

/// A user as the API shows it: no hashes or secrets.
#[derive(Debug, Clone, Serialize)]
pub struct PublicUser {
    pub id: String,
    pub username: String,
    pub role: Role,
    pub two_factor: bool,
    pub recovery_left: usize,
    pub disabled: bool,
    pub created: u64,
    pub last_login: Option<u64>,
}

impl From<&User> for PublicUser {
    fn from(u: &User) -> Self {
        Self {
            id: u.id.clone(),
            username: u.username.clone(),
            role: u.role,
            two_factor: u.totp.is_some(),
            recovery_left: u.recovery.len(),
            disabled: u.disabled,
            created: u.created,
            last_login: u.last_login,
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
struct File {
    users: Vec<User>,
}

pub struct Users {
    path: PathBuf,
    users: RwLock<Vec<User>>,
    /// Serializes writes to disk.
    save_lock: tokio::sync::Mutex<()>,
    /// Secrets shown during 2FA setup, until confirmed with a first code.
    enrolling: Mutex<HashMap<String, (String, Instant)>>,
    /// Last accepted TOTP time step per user, so a code works only once.
    last_step: Mutex<HashMap<String, u64>>,
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl Users {
    /// Loads `users.json`. Without one, a password from before accounts existed becomes the
    /// first admin.
    pub fn load(data_dir: &Path, legacy_hash: Option<String>) -> anyhow::Result<Self> {
        let path = data_dir.join("users.json");
        let file: File = match std::fs::read_to_string(&path) {
            Ok(s) => serde_json::from_str(&s)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => File::default(),
            Err(e) => return Err(e.into()),
        };
        let mut users = file.users;
        if users.is_empty()
            && let Some(hash) = legacy_hash
        {
            users.push(User {
                id: new_id(),
                username: "admin".into(),
                role: Role::Admin,
                password_hash: hash,
                totp: None,
                recovery: vec![],
                disabled: false,
                created: now(),
                last_login: None,
            });
            write_private(&path, &serde_json::to_vec_pretty(&File { users: users.clone() })?)?;
            tracing::info!("panel password moved to the first account, user name \"admin\"");
        }
        Ok(Self {
            path,
            users: RwLock::new(users),
            save_lock: Default::default(),
            enrolling: Default::default(),
            last_step: Default::default(),
        })
    }

    pub fn is_empty(&self) -> bool {
        self.users.read().unwrap().is_empty()
    }

    pub fn get(&self, id: &str) -> Option<User> {
        self.users.read().unwrap().iter().find(|u| u.id == id).cloned()
    }

    pub fn by_name(&self, name: &str) -> Option<User> {
        let name = name.trim();
        self.users
            .read()
            .unwrap()
            .iter()
            .find(|u| u.username.eq_ignore_ascii_case(name))
            .cloned()
    }

    /// The only account, for a sign-in that names none (panels from before accounts).
    pub fn single(&self) -> Option<User> {
        let u = self.users.read().unwrap();
        (u.len() == 1).then(|| u[0].clone())
    }

    pub fn list(&self) -> Vec<User> {
        self.users.read().unwrap().clone()
    }

    /// Changes users in memory and on disk, all or nothing. `f` may refuse with an error.
    pub async fn update<R>(
        &self,
        f: impl FnOnce(&mut Vec<User>) -> Result<R, crate::error::AppError>,
    ) -> Result<R, crate::error::AppError> {
        let _g = self.save_lock.lock().await;
        let mut next = self.list();
        let r = f(&mut next)?;
        let bytes = serde_json::to_vec_pretty(&File { users: next.clone() }).map_err(anyhow::Error::from)?;
        let path = self.path.clone();
        tokio::task::spawn_blocking(move || write_private(&path, &bytes))
            .await
            .map_err(anyhow::Error::from)??;
        *self.users.write().unwrap() = next;
        Ok(r)
    }

    pub fn start_enroll(&self, user_id: &str) -> String {
        let secret = base32_encode(&random::<20>());
        let mut m = self.enrolling.lock().unwrap();
        m.retain(|_, (_, t)| t.elapsed() < ENROLL_TTL);
        m.insert(user_id.to_owned(), (secret.clone(), Instant::now()));
        secret
    }

    pub fn take_enroll(&self, user_id: &str, code: &str) -> Option<String> {
        let mut m = self.enrolling.lock().unwrap();
        let (secret, at) = m.get(user_id)?.clone();
        if at.elapsed() >= ENROLL_TTL {
            m.remove(user_id);
            return None;
        }
        let step = totp_match(&secret, code, now())?;
        m.remove(user_id);
        self.last_step.lock().unwrap().insert(user_id.to_owned(), step);
        Some(secret)
    }

    /// Checks a 6-digit code against the user's secret. Each code is accepted only once.
    pub fn check_totp(&self, user: &User, code: &str) -> bool {
        let Some(secret) = &user.totp else { return false };
        let Some(step) = totp_match(secret, code, now()) else {
            return false;
        };
        let mut last = self.last_step.lock().unwrap();
        if last.get(&user.id).is_some_and(|l| step <= *l) {
            return false;
        }
        last.insert(user.id.clone(), step);
        true
    }
}

pub fn new_id() -> String {
    hex::encode(random::<8>())
}

fn random<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    rand::fill(&mut b);
    b
}

pub fn valid_username(name: &str) -> bool {
    let n = name.chars().count();
    (1..=40).contains(&n)
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '.' | '_' | '-' | '@'))
}

pub fn check_password_rules(pw: &str) -> Result<(), String> {
    if pw.chars().count() < MIN_PASSWORD {
        return Err(format!("Use at least {MIN_PASSWORD} characters."));
    }
    if pw.len() > MAX_PASSWORD {
        return Err("That password is too long.".into());
    }
    Ok(())
}

/// Argon2 hash, off the async threads.
pub async fn hash_password(pw: String) -> anyhow::Result<String> {
    tokio::task::spawn_blocking(move || {
        Argon2::default()
            .hash_password(pw.as_bytes())
            .map(|h| h.to_string())
            .map_err(|e| anyhow::anyhow!("hashing failed: {e}"))
    })
    .await?
}

/// Verifies off the async threads. `hash` None still spends the time, so a wrong user name
/// takes as long as a wrong password.
pub async fn verify_password(hash: Option<String>, pw: String) -> bool {
    tokio::task::spawn_blocking(move || {
        let dummy;
        let h = match &hash {
            Some(h) => h.as_str(),
            None => {
                dummy = dummy_hash();
                dummy.as_str()
            }
        };
        let ok = PasswordHash::new(h).is_ok_and(|h| Argon2::default().verify_password(pw.as_bytes(), &h).is_ok());
        ok && hash.is_some()
    })
    .await
    .unwrap_or(false)
}

fn dummy_hash() -> String {
    static H: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    H.get_or_init(|| {
        Argon2::default()
            .hash_password(b"nexus-no-such-user")
            .map(|h| h.to_string())
            .unwrap_or_default()
    })
    .clone()
}

// ---- TOTP (RFC 6238: HMAC-SHA1, 6 digits, 30 s) ----

fn hotp(secret: &[u8], counter: u64) -> u32 {
    let mut mac = <Hmac<Sha1> as KeyInit>::new_from_slice(secret).expect("any key length");
    mac.update(&counter.to_be_bytes());
    let r = mac.finalize().into_bytes();
    let off = (r[r.len() - 1] & 0x0f) as usize;
    let bin = u32::from_be_bytes([r[off] & 0x7f, r[off + 1], r[off + 2], r[off + 3]]);
    bin % 1_000_000
}

/// The time step a code belongs to, allowing one step of clock drift either way.
fn totp_match(secret_b32: &str, code: &str, unix: u64) -> Option<u64> {
    let code: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    if code.len() != 6 || !code.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let secret = base32_decode(secret_b32)?;
    let now = unix / 30;
    (now.saturating_sub(1)..=now + 1).find(|&step| {
        let expected = format!("{:06}", hotp(&secret, step));
        crate::auth::token_matches(&code, &expected)
    })
}

pub fn otpauth_uri(issuer: &str, username: &str, secret: &str) -> String {
    let label = enc(&format!("{issuer}:{username}"));
    format!(
        "otpauth://totp/{label}?secret={secret}&issuer={}&algorithm=SHA1&digits=6&period=30",
        enc(issuer)
    )
}

fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// QR code of the otpauth URI as an SVG, for scanning with an authenticator app.
pub fn qr_svg(data: &str) -> String {
    match qrcode::QrCode::new(data.as_bytes()) {
        Ok(code) => code
            .render::<qrcode::render::svg::Color>()
            .min_dimensions(200, 200)
            .quiet_zone(true)
            .build(),
        Err(_) => String::new(),
    }
}

const B32: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

pub fn base32_encode(data: &[u8]) -> String {
    let mut out = String::new();
    let (mut buf, mut bits) = (0u32, 0u32);
    for &b in data {
        buf = (buf << 8) | b as u32;
        bits += 8;
        while bits >= 5 {
            out.push(B32[((buf >> (bits - 5)) & 31) as usize] as char);
            bits -= 5;
        }
    }
    if bits > 0 {
        out.push(B32[((buf << (5 - bits)) & 31) as usize] as char);
    }
    out
}

pub fn base32_decode(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut buf, mut bits) = (0u32, 0u32);
    for c in s.chars().filter(|c| *c != '=' && !c.is_whitespace()) {
        let v = B32.iter().position(|&x| x as char == c.to_ascii_uppercase())? as u32;
        buf = (buf << 5) | v;
        bits += 5;
        if bits >= 8 {
            out.push((buf >> (bits - 8)) as u8);
            bits -= 8;
        }
    }
    Some(out)
}

// ---- recovery codes ----

/// Ten new codes like `K7M2Q-9XH4C`, and the hashes to store.
pub fn new_recovery_codes() -> (Vec<String>, Vec<String>) {
    const ALPHABET: &[u8] = b"23456789ABCDEFGHJKMNPQRSTUVWXYZ";
    let mut plain = Vec::new();
    for _ in 0..RECOVERY_CODES {
        let b = random::<10>();
        let s: String = b
            .iter()
            .map(|x| ALPHABET[*x as usize % ALPHABET.len()] as char)
            .collect();
        plain.push(format!("{}-{}", &s[..5], &s[5..]));
    }
    let hashes = plain.iter().map(|c| recovery_hash(c)).collect();
    (plain, hashes)
}

pub fn recovery_hash(code: &str) -> String {
    let norm: String = code
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_uppercase())
        .collect();
    hex::encode(Sha256::digest(norm.as_bytes()))
}

/// Looks like a recovery code rather than a 6-digit TOTP code.
pub fn is_recovery_shape(code: &str) -> bool {
    code.chars().filter(|c| c.is_ascii_alphanumeric()).count() == 10
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base32_roundtrip() {
        assert_eq!(base32_encode(b"foobar"), "MZXW6YTBOI");
        assert_eq!(base32_decode("MZXW6YTBOI").unwrap(), b"foobar");
        let r = random::<20>();
        assert_eq!(base32_decode(&base32_encode(&r)).unwrap(), r);
    }

    #[test]
    fn rfc6238_vectors() {
        // RFC 6238 appendix B, SHA1 secret "12345678901234567890", last 6 digits.
        let secret = b"12345678901234567890";
        assert_eq!(hotp(secret, 59 / 30), 287082);
        assert_eq!(hotp(secret, 1111111109 / 30), 81804);
        assert_eq!(hotp(secret, 1234567890 / 30), 5924);
        let b32 = base32_encode(secret);
        assert_eq!(totp_match(&b32, "287082", 59), Some(1));
        assert_eq!(totp_match(&b32, "081804", 1111111109), Some(1111111109 / 30));
        // One step of drift is fine, two is not.
        assert!(totp_match(&b32, "287082", 59 + 30).is_some());
        assert!(totp_match(&b32, "287082", 59 + 61).is_none());
        assert!(totp_match(&b32, "28708", 59).is_none());
    }

    #[test]
    fn totp_code_works_once() {
        let d = std::env::temp_dir().join(format!("nexus-users-{}", uuid::Uuid::new_v4()));
        let users = Users::load(&d, Some("h".into())).unwrap();
        let mut u = users.list().pop().unwrap();
        let secret = base32_encode(b"12345678901234567890");
        u.totp = Some(secret.clone());
        let raw = base32_decode(&secret).unwrap();
        let code = format!("{:06}", hotp(&raw, now() / 30));
        assert!(users.check_totp(&u, &code));
        assert!(!users.check_totp(&u, &code), "replayed code");
    }

    #[test]
    fn legacy_password_becomes_admin() {
        let d = std::env::temp_dir().join(format!("nexus-users-{}", uuid::Uuid::new_v4()));
        let users = Users::load(&d, Some("$argon2id$old".into())).unwrap();
        let admin = users.by_name("ADMIN").unwrap();
        assert_eq!(admin.role, Role::Admin);
        assert_eq!(admin.password_hash, "$argon2id$old");
        // Saved, so a second start keeps it even without the legacy hash.
        let again = Users::load(&d, None).unwrap();
        assert!(again.by_name("admin").is_some());
        let fresh = Users::load(&d.join("x"), None).unwrap();
        assert!(fresh.is_empty());
    }

    #[test]
    fn recovery_codes_shape() {
        let (plain, hashes) = new_recovery_codes();
        assert_eq!(plain.len(), 10);
        assert!(is_recovery_shape(&plain[0]));
        assert_eq!(recovery_hash(&plain[0].to_lowercase()), hashes[0]);
        assert!(!is_recovery_shape("123456"));
    }

    #[test]
    fn usernames() {
        assert!(valid_username("anna.m"));
        assert!(!valid_username(""));
        assert!(!valid_username("a b"));
        assert!(!valid_username("<x>"));
    }

    #[test]
    fn roles_order() {
        assert!(Role::Admin > Role::Operator && Role::Operator > Role::Viewer);
    }
}
