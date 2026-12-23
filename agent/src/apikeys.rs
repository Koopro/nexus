//! API keys for scripts and dashboards: limited to the viewer or operator role, with an end
//! date, shown once and stored as a hash in `data_dir/apikeys.json`. Hub only.
//!
//! A key is not a person: it can't sign in, open consoles, or touch accounts, machines and
//! credentials.

use std::{
    path::{Path, PathBuf},
    sync::RwLock,
};

use axum::{
    Extension, Json,
    extract::{Path as UrlPath, State},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::{
    AppState,
    accounts::{ClientIp, actor},
    auth::{Principal, token_matches},
    error::{AppError, AppResult},
    users::{self, Role, now},
};

/// Tells a key from a machine token, and lets secret scanners find leaked ones.
pub const PREFIX: &str = "nxk_";
const MAX_KEYS: usize = 50;
const MAX_DAYS: u64 = 365;
/// "Last used" is written down at most this often.
const TOUCH: u64 = 3600;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Key {
    id: String,
    name: String,
    role: Role,
    /// SHA-256 of the key. It is 256 random bits, so a slow password hash would add nothing.
    hash: String,
    created: u64,
    expires: u64,
    #[serde(default)]
    last_used: u64,
}

pub struct ApiKeys {
    path: PathBuf,
    keys: RwLock<Vec<Key>>,
}

fn hash(key: &str) -> String {
    hex::encode(Sha256::digest(key.as_bytes()))
}

impl ApiKeys {
    pub fn load(data_dir: &Path) -> anyhow::Result<Self> {
        let path = data_dir.join("apikeys.json");
        let keys = match std::fs::read(&path) {
            Ok(b) => serde_json::from_slice(&b)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => vec![],
            Err(e) => return Err(e.into()),
        };
        Ok(Self {
            path,
            keys: RwLock::new(keys),
        })
    }

    /// Name and role of a valid key. The role is capped here too, whatever the file says.
    pub fn check(&self, given: &str, t: u64) -> Option<(String, Role)> {
        let h = hash(given);
        let mut stale = false;
        let found = {
            let keys = self.keys.read().unwrap();
            let k = keys.iter().find(|k| token_matches(&k.hash, &h))?;
            if k.expires <= t {
                return None;
            }
            stale |= t.saturating_sub(k.last_used) >= TOUCH;
            (k.name.clone(), k.role.min(Role::Operator))
        };
        if stale {
            let mut keys = self.keys.write().unwrap();
            if let Some(k) = keys.iter_mut().find(|k| k.hash == h) {
                k.last_used = t;
            }
            let _ = self.write(&keys);
        }
        Some(found)
    }

    fn write(&self, keys: &[Key]) -> anyhow::Result<()> {
        crate::setup::write_private(&self.path, &serde_json::to_vec_pretty(keys)?)
    }

    /// All or nothing, in memory and on disk.
    fn change<R>(&self, f: impl FnOnce(&mut Vec<Key>) -> AppResult<R>) -> AppResult<R> {
        let mut keys = self.keys.write().unwrap();
        let mut next = keys.clone();
        let r = f(&mut next)?;
        self.write(&next)?;
        *keys = next;
        Ok(r)
    }
}

/// `GET /api/keys`: never the key itself.
pub async fn list(State(state): State<AppState>) -> Json<Value> {
    let keys = state.api_keys.keys.read().unwrap();
    let list: Vec<Value> = keys
        .iter()
        .map(|k| {
            json!({ "id": k.id, "name": k.name, "role": k.role, "created": k.created,
                    "expires": k.expires, "last_used": (k.last_used > 0).then_some(k.last_used) })
        })
        .collect();
    Json(json!(list))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewKey {
    name: String,
    role: Role,
    days: u64,
}

/// `POST /api/keys`: the only answer that holds the key.
pub async fn create(
    State(state): State<AppState>,
    Extension(who): Extension<Principal>,
    ClientIp(ip): ClientIp,
    Json(b): Json<NewKey>,
) -> AppResult<Json<Value>> {
    let name = b.name.trim().to_owned();
    if name.is_empty() || name.chars().count() > 60 || name.chars().any(char::is_control) {
        return Err(AppError::bad_request("Give the key a name of at most 60 characters."));
    }
    if b.role > Role::Operator {
        return Err(AppError::bad_request(
            "A key can be a viewer or an operator, not an admin.",
        ));
    }
    if !(1..=MAX_DAYS).contains(&b.days) {
        return Err(AppError::bad_request("A key lasts between 1 and 365 days."));
    }
    let mut raw = [0u8; 32];
    rand::fill(&mut raw);
    let key = format!("{PREFIX}{}", hex::encode(raw));
    let t = now();
    let stored = Key {
        id: users::new_id(),
        name: name.clone(),
        role: b.role,
        hash: hash(&key),
        created: t,
        expires: t + b.days * 86_400,
        last_used: 0,
    };
    state.api_keys.change(|all| {
        if all.len() >= MAX_KEYS {
            return Err(AppError::bad_request("Delete a key you no longer need first."));
        }
        if all.iter().any(|k| k.name.eq_ignore_ascii_case(&stored.name)) {
            return Err(AppError::bad_request("There is already a key with that name."));
        }
        all.push(stored);
        Ok(())
    })?;
    let what = format!("{name} ({})", b.role.as_str());
    state
        .audit
        .event(Some(&actor(&who)), ip, "key.create", Some(&what), true);
    Ok(Json(json!({ "key": key })))
}

/// `DELETE /api/keys/{id}`: works from the next request on.
pub async fn remove(
    State(state): State<AppState>,
    Extension(who): Extension<Principal>,
    ClientIp(ip): ClientIp,
    UrlPath(id): UrlPath<String>,
) -> AppResult<Json<Value>> {
    let name = state.api_keys.change(|all| {
        let at = all
            .iter()
            .position(|k| k.id == id)
            .ok_or_else(|| AppError::not_found("no such key"))?;
        Ok(all.remove(at).name)
    })?;
    state
        .audit
        .event(Some(&actor(&who)), ip, "key.delete", Some(&name), true);
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_expire_and_never_exceed_operator() {
        let dir = std::env::temp_dir().join(format!("nexus-keys-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let keys = ApiKeys::load(&dir).unwrap();
        let key = |name: &str, role| Key {
            id: name.into(),
            name: name.into(),
            role,
            hash: hash(name),
            created: 0,
            expires: 10_000,
            last_used: 0,
        };
        keys.change(|all| {
            all.extend([key("view", Role::Viewer), key("edited", Role::Admin)]);
            Ok(())
        })
        .unwrap();
        assert_eq!(keys.check("view", 9_000), Some(("view".into(), Role::Viewer)));
        assert_eq!(keys.check("edited", 9_000).unwrap().1, Role::Operator);
        assert_eq!(keys.check("view", 10_000), None);
        assert_eq!(keys.check("nope", 1), None);
        // Used and kept across a restart; the key itself is not in the file.
        let again = ApiKeys::load(&dir).unwrap();
        assert_eq!(again.keys.read().unwrap()[0].last_used, 9_000);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
