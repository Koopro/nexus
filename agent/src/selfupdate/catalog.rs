//! Official plugin packages that don't ship inside the binary: `plugins.json` of a release, one
//! object of package id to package text, listed in the signed `SHA256SUMS`.
//!
//! The hub downloads the three files and hands them to the panel; the machine that installs a
//! package gets all of them back and checks signature, version and checksum with its own
//! built-in key. Neither the hub, the browser nor a changed download can slip in another
//! package under the "official" label. Machines never go online for this.

use std::collections::BTreeMap;

use axum::{Json, extract::State};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{PublicKey, SIG, SUMS, SelfUpdate, check_now, download_small, verify};
use crate::{
    AppState, VERSION,
    error::{AppError, AppResult},
    plugins::package::Package,
};

const FILE: &str = "plugins.json";
const MAX: usize = 1024 * 1024;

/// `plugins.json` with what proves where it comes from.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignedPlugins {
    version: String,
    sums: String,
    signature: String,
    catalog: String,
}

impl SignedPlugins {
    /// The packages by id, if the maintainers signed them for a release that is not older than
    /// `current`: an old signed list can't bring back a package that was fixed since.
    fn open(&self, key: &PublicKey, current: &str) -> Result<BTreeMap<String, String>, String> {
        let version = verify::parse_version(&self.version).ok_or("the plugin list has no version")?;
        if verify::parse_version(current).is_some_and(|c| version < c) {
            return Err(format!(
                "the plugin list is from {version}, older than this Nexus {current}"
            ));
        }
        verify::verify_sums(key, self.sums.as_bytes(), &self.signature, &version)?;
        let expected = verify::sum_for(&self.sums, FILE).ok_or("this release has no plugin list")?;
        if Sha256::digest(self.catalog.as_bytes()).as_slice() != expected {
            return Err("the plugin list does not match its signed checksum".into());
        }
        serde_json::from_str(&self.catalog).map_err(|e| format!("the plugin list can't be read: {e}"))
    }
}

impl SelfUpdate {
    /// One official package out of a signed list.
    pub fn official_package(&self, signed: &SignedPlugins, id: &str) -> Result<String, String> {
        let key = self
            .key
            .as_ref()
            .ok_or("this build has no update key, so it cannot check that a plugin is genuine")?;
        signed
            .open(key, VERSION)?
            .remove(id)
            .ok_or_else(|| "no such official plugin".into())
    }
}

async fn download(state: &AppState) -> Result<SignedPlugins, String> {
    let latest = async || state.selfupdate.check.read().await.latest.clone();
    if latest().await.is_none_or(|l| l.building) {
        check_now(state).await;
    }
    let release = latest().await.ok_or("no release found")?;
    let mut cached = state.selfupdate.plugins.lock().await;
    if let Some(s) = &*cached
        && s.version == release.version
    {
        return Ok(s.clone());
    }
    if release.asset(FILE).is_none() {
        return Err(format!("Nexus {} has no plugin list", release.version));
    }
    let mut files = vec![];
    for name in [SUMS, SIG, FILE] {
        let raw = download_small(state, &release, name, MAX).await?;
        let text = String::from_utf8(raw).map_err(|_| format!("{name} is not text"))?;
        files.push(text);
    }
    let [sums, signature, catalog] = <[String; 3]>::try_from(files).unwrap_or_default();
    let signed = SignedPlugins {
        version: release.version,
        sums,
        signature,
        catalog,
    };
    *cached = Some(signed.clone());
    Ok(signed)
}

/// `GET /api/plugin-catalog` (admins): official packages of the latest release that a machine
/// can install, and the signed files to install them with. Goes online only where looking for
/// updates is allowed.
pub async fn get(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let refuse = |e: String| AppError::unavailable(e);
    let Some(key) = &state.selfupdate.key else {
        return Err(refuse("this build has no update key".into()));
    };
    if !state.cfg.update.check {
        return Err(refuse("looking for updates is turned off ([update] check)".into()));
    }
    let signed = download(&state).await.map_err(refuse)?;
    let packages = signed.open(key, VERSION).map_err(refuse)?;
    let list: Vec<Value> = packages
        .values()
        // One written for a newer Nexus is left out rather than offered and refused.
        .filter_map(|t| Some((t, Package::parse(t.as_bytes()).ok()?)))
        .map(|(t, p)| crate::plugins::api::catalog_entry(&p, t))
        .collect();
    Ok(Json(json!({ "packages": list, "signed": signed })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::selfupdate::verify::tests::{keypair, pubkey_text, sign};

    fn signed(version: &str, catalog: &str) -> (PublicKey, SignedPlugins) {
        let (sk, id) = keypair();
        let sums = format!("{}  {FILE}\n", hex::encode(Sha256::digest(catalog)));
        let signature = sign(&sk, id, sums.as_bytes(), &format!("nexus {version}"), true);
        let s = SignedPlugins {
            version: version.into(),
            sums,
            signature,
            catalog: catalog.into(),
        };
        (PublicKey::parse(&pubkey_text(&sk, id)).unwrap(), s)
    }

    #[test]
    fn only_the_signed_list_opens() {
        let (key, s) = signed("1.0.0-alpha.6", r#"{"demo":"{}"}"#);
        assert_eq!(s.open(&key, "1.0.0-alpha.6").unwrap()["demo"], "{}");
        assert!(s.open(&key, "1.0.0-alpha.5").is_ok());
        // An old list on a newer Nexus.
        assert!(s.open(&key, "1.0.0-alpha.7").unwrap_err().contains("older"));
        let mut changed = s.clone();
        changed.catalog = r#"{"demo":"{} "}"#.into();
        assert!(changed.open(&key, "1.0.0-alpha.6").unwrap_err().contains("checksum"));
        let mut newer = s.clone();
        newer.version = "9.0.0".into();
        assert!(newer.open(&key, "1.0.0-alpha.6").is_err());
        let mut resummed = changed;
        resummed.sums = format!("{}  {FILE}\n", hex::encode(Sha256::digest(&resummed.catalog)));
        assert!(resummed.open(&key, "1.0.0-alpha.6").is_err());
    }
}
