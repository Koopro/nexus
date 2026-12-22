//! Plugins: packages that let Nexus show and change another app (Jellyfin, Home Assistant, ...)
//! without opening that app's own dashboard.
//!
//! A package is data, not code (see `package.rs`). Each machine keeps the packages it has
//! installed and its connections in `data_dir/plugins.json` (mode 0600): the package text as
//! approved, its SHA-256, which actions an admin turned off or made admin-only, and per
//! connection the app's address and token. Tokens never leave the machine. The hub reaches a
//! machine's connections through the usual `/api/nodes/{id}/plugins/...` proxy, so an app
//! that only one machine can reach is used from that machine.
//!
//! Requests go out when someone opens a plugin page or the start page with a plugin tile, presses
//! a button or saves a form. Only a plugin alert rule on the hub reads in the background: the
//! few `summary` values of each package, every five minutes.

pub mod api;
pub mod net;
pub mod official;
pub mod package;

use std::{
    collections::BTreeMap,
    net::IpAddr,
    path::PathBuf,
    sync::{Arc, atomic::Ordering},
};

use reqwest::header::HeaderValue;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::RwLock;

use self::package::{Block, FieldKind, Format, Package, ParamKind, Risk};

const FILE: &str = "plugins.json";
const MAX_ROWS: usize = 500;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// Ships inside Nexus.
    Official,
    /// Uploaded by an admin: not checked by the Nexus project.
    File,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Installed {
    pub id: String,
    pub source: Source,
    pub sha256: String,
    /// The package exactly as approved.
    pub text: String,
    /// Actions and forms an admin turned off.
    #[serde(default)]
    pub disabled: Vec<String>,
    /// Change actions an admin made admin-only.
    #[serde(default)]
    pub admin_only: Vec<String>,
    pub installed: u64,
    #[serde(skip)]
    pub package: Option<Arc<Package>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Conn {
    pub id: String,
    pub package: String,
    pub name: String,
    pub url: String,
    pub secret: String,
    /// Connect to this IP instead of looking the host name up.
    #[serde(default)]
    pub address: Option<IpAddr>,
    /// The address was in the LAN when the connection was saved.
    pub lan: bool,
    /// An admin agreed to send the token unencrypted (LAN addresses only).
    #[serde(default)]
    pub allow_http: bool,
    /// Only reading: every action and form is refused.
    #[serde(default)]
    pub readonly: bool,
    pub created: u64,
}

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    #[serde(default)]
    packages: Vec<Installed>,
    #[serde(default)]
    connections: Vec<Conn>,
}

pub struct Plugins {
    path: PathBuf,
    saved: RwLock<Saved>,
    /// The last summary, so several open panels and the alert check ask each app once a minute.
    summary: tokio::sync::Mutex<Option<(std::time::Instant, Value)>>,
    /// Set on every save. Not the lock above: a save holds `saved`, which a summary waits for.
    summary_stale: std::sync::atomic::AtomicBool,
}

const SUMMARY_TTL: std::time::Duration = std::time::Duration::from_secs(50);

pub fn sha256(text: &str) -> String {
    hex::encode(Sha256::digest(text.as_bytes()))
}

fn new_id() -> String {
    let mut b = [0u8; 6];
    rand::fill(&mut b);
    hex::encode(b)
}

impl Plugins {
    pub fn load(data_dir: &std::path::Path) -> anyhow::Result<Arc<Self>> {
        let path = data_dir.join(FILE);
        let mut saved: Saved = match std::fs::read(&path) {
            Ok(b) => serde_json::from_slice(&b)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Saved::default(),
            Err(e) => return Err(e.into()),
        };
        for p in &mut saved.packages {
            // A package whose text no longer matches what was approved stays off.
            if sha256(&p.text) != p.sha256 {
                tracing::warn!(
                    "plugin {}: package changed on disk since it was approved; it stays off",
                    p.id
                );
                continue;
            }
            match Package::parse(p.text.as_bytes()) {
                Ok(pkg) if pkg.id == p.id => p.package = Some(Arc::new(pkg)),
                _ => tracing::warn!("plugin {}: package can't be read; it stays off", p.id),
            }
        }
        let me = Self {
            path,
            saved: RwLock::new(saved),
            summary: Default::default(),
            summary_stale: Default::default(),
        };
        me.migrate(data_dir)?;
        Ok(Arc::new(me))
    }

    async fn save(&self, s: &Saved) -> anyhow::Result<()> {
        let bytes = serde_json::to_vec_pretty(s)?;
        let path = self.path.clone();
        tokio::task::spawn_blocking(move || crate::setup::write_private(&path, &bytes)).await??;
        self.summary_stale.store(true, Ordering::Relaxed);
        Ok(())
    }

    /// The `summary` values of every connection, for start page tiles and alerts.
    pub async fn summary(&self) -> Value {
        // Held while asking: a second caller waits for the first one's answer.
        let mut cached = self.summary.lock().await;
        if !self.summary_stale.swap(false, Ordering::Relaxed)
            && let Some((at, v)) = &*cached
            && at.elapsed() < SUMMARY_TTL
        {
            return v.clone();
        }
        let open: Vec<(Conn, Arc<Package>)> = {
            let s = self.saved.read().await;
            s.connections
                .iter()
                .filter_map(|c| {
                    let p = s.packages.iter().find(|p| p.id == c.package)?.package.clone()?;
                    Some((c.clone(), p))
                })
                .collect()
        };
        let all = futures_util::future::join_all(open.iter().map(|(c, p)| summarize(c, p))).await;
        let v = Value::Array(all);
        *cached = Some((std::time::Instant::now(), v.clone()));
        v
    }

    /// Package and connection for a request, with the token header ready.
    async fn open(&self, conn_id: &str) -> Option<(Conn, Installed, Arc<Package>)> {
        let s = self.saved.read().await;
        let c = s.connections.iter().find(|c| c.id == conn_id)?.clone();
        let i = s.packages.iter().find(|p| p.id == c.package)?.clone();
        let p = i.package.clone()?;
        Some((c, i, p))
    }

    /// Moves the built-in Jellyfin card and Home Assistant page into their plugins, once.
    fn migrate(&self, data_dir: &std::path::Path) -> anyhow::Result<()> {
        self.migrate_jellyfin(data_dir)?;
        self.migrate_home_assistant(data_dir)
    }

    fn adopt(&self, s: &mut Saved, conns: Vec<Conn>, old: &std::path::Path) -> anyhow::Result<()> {
        for c in &conns {
            if !s.packages.iter().any(|p| p.id == c.package) {
                let text = official::get(&c.package).expect("official package").to_owned();
                let pkg = Package::parse(text.as_bytes()).map_err(anyhow::Error::msg)?;
                s.packages.push(Installed {
                    id: pkg.id.clone(),
                    source: Source::Official,
                    sha256: sha256(&text),
                    text,
                    disabled: vec![],
                    admin_only: vec![],
                    installed: crate::users::now(),
                    package: Some(Arc::new(pkg)),
                });
            }
        }
        s.connections.extend(conns);
        crate::setup::write_private(&self.path, &serde_json::to_vec_pretty(&*s)?)?;
        let mut done = old.as_os_str().to_owned();
        done.push(".migrated");
        std::fs::rename(old, done)?;
        Ok(())
    }

    /// The old Jellyfin playback card (`jellyfin-health.toml`) becomes a read-only connection
    /// of the official Jellyfin plugin. Its token stays on this machine.
    fn migrate_jellyfin(&self, data_dir: &std::path::Path) -> anyhow::Result<()> {
        #[derive(Deserialize)]
        struct Old {
            base_url: String,
            address: Option<IpAddr>,
            api_key: String,
        }
        let old_path = data_dir.join("jellyfin-health.toml");
        let Ok(raw) = std::fs::read_to_string(&old_path) else {
            return Ok(());
        };
        let Ok(old) = toml::from_str::<Old>(&raw) else {
            tracing::warn!("jellyfin-health.toml can't be read; connect Jellyfin again under Plugins");
            return Ok(());
        };
        let Ok(base) = net::parse_base(&old.base_url) else {
            return Ok(());
        };
        let conn = Conn {
            id: new_id(),
            package: "jellyfin".into(),
            name: "Jellyfin".into(),
            allow_http: base.scheme() == "http",
            url: base.to_string(),
            secret: old.api_key,
            address: old.address,
            // The old card only allowed LAN and loopback addresses.
            lan: true,
            // The card could only read; changing things needs an admin to say so.
            readonly: true,
            created: crate::users::now(),
        };
        let mut s = self.saved.try_write().expect("not shared yet");
        self.adopt(&mut s, vec![conn], &old_path)?;
        tracing::info!("Jellyfin playback card moved to the Jellyfin plugin (read-only until an admin allows changes)");
        Ok(())
    }

    /// `homeassistant.json` of the built-in page: every instance with a token becomes a
    /// connection of the Home Assistant plugin. Instances without a token had nothing to move.
    fn migrate_home_assistant(&self, data_dir: &std::path::Path) -> anyhow::Result<()> {
        #[derive(Deserialize)]
        struct Old {
            name: String,
            url: String,
            #[serde(default)]
            token: Option<String>,
        }
        let old_path = data_dir.join("homeassistant.json");
        let Ok(raw) = std::fs::read_to_string(&old_path) else {
            return Ok(());
        };
        let Ok(old) = serde_json::from_str::<Vec<Old>>(&raw) else {
            tracing::warn!("homeassistant.json can't be read; connect Home Assistant again under Plugins");
            return Ok(());
        };
        let mut conns = vec![];
        for o in old {
            let (Some(token), Ok(base)) = (o.token.filter(|t| !t.is_empty()), net::parse_base(&o.url)) else {
                continue;
            };
            // Which side of the LAN border it is on decides how it may be reached from now on.
            let Some(lan) = net::lan_now(&base) else {
                tracing::warn!(url = %o.url, "Home Assistant: can't resolve the address; connect it again under Plugins");
                continue;
            };
            if base.scheme() == "http" && !lan {
                tracing::warn!(url = %o.url, "Home Assistant over the internet without https is not moved; connect it with https://");
                continue;
            }
            conns.push(Conn {
                id: new_id(),
                package: "home-assistant".into(),
                name: o.name.chars().take(60).collect(),
                allow_http: base.scheme() == "http",
                url: base.to_string(),
                secret: token,
                address: None,
                lan,
                // The page could restart, update, back up and toggle already.
                readonly: false,
                created: crate::users::now(),
            });
        }
        let n = conns.len();
        let mut s = self.saved.try_write().expect("not shared yet");
        self.adopt(&mut s, conns, &old_path)?;
        tracing::info!("Home Assistant: {n} connection(s) moved to the Home Assistant plugin");
        Ok(())
    }
}

fn target(c: &Conn) -> Result<net::Target, String> {
    Ok(net::Target {
        base: net::parse_base(&c.url)?,
        address: c.address,
        lan: c.lan,
        allow_http: c.allow_http,
    })
}

/// The token header for a connection. The value is marked sensitive (kept out of logs).
fn auth_header(p: &Package, secret: &str) -> Result<(String, HeaderValue), String> {
    if secret.is_empty()
        || secret.len() > 1024
        || !secret
            .bytes()
            .all(|b| (0x21..0x7f).contains(&b) && b != b'"' && b != b'\\')
    {
        return Err("The token contains characters a token can't have.".into());
    }
    let mut v = HeaderValue::from_str(&p.connection.auth.value.replace("{secret}", secret))
        .map_err(|_| "bad token".to_string())?;
    v.set_sensitive(true);
    Ok((p.connection.auth.header.clone(), v))
}

async fn get_json(c: &Conn, p: &Package, path: &str) -> Result<Value, String> {
    if let Some(t) = path.strip_prefix("ws:") {
        return net::ha_command(&target(c)?, &c.secret, json!({ "type": t })).await;
    }
    let (h, v) = auth_header(p, &c.secret)?;
    let (status, body) = net::send(&target(c)?, (&h, &v), reqwest::Method::GET, path, None).await?;
    match status {
        200..=299 => Ok(body),
        401 | 403 => Err(format!("{} refused the token (HTTP {status}).", p.name)),
        _ => Err(format!("{} answered HTTP {status}.", p.name)),
    }
}

/// Builds a JSON object by inserting: `collect()` into a map sorts first, and every call site
/// would compile its own sort.
pub(crate) fn to_map(items: impl Iterator<Item = (String, Value)>) -> Map<String, Value> {
    let mut m = Map::new();
    for (k, v) in items {
        m.insert(k, v);
    }
    m
}

/// A value fit to show: scalars only, strings cut to 300 characters.
fn scalar(v: Option<&Value>) -> Value {
    match v {
        Some(Value::String(s)) => Value::String(s.chars().filter(|c| !c.is_control()).take(300).collect()),
        Some(v @ (Value::Number(_) | Value::Bool(_))) => v.clone(),
        _ => Value::Null,
    }
}

fn list<'a>(answer: &'a Value, items: &str) -> &'a [Value] {
    answer
        .pointer(items)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

/// The last `n` lines of a text answer, without terminal colours or other control characters.
async fn get_log(c: &Conn, p: &Package, path: &str, n: usize) -> Result<String, String> {
    let (h, v) = auth_header(p, &c.secret)?;
    let (status, raw) = net::send_raw(&target(c)?, (&h, &v), reqwest::Method::GET, path, None).await?;
    if !(200..300).contains(&status) {
        return Err(format!("{} answered HTTP {status}.", p.name));
    }
    Ok(last_lines(&String::from_utf8_lossy(&raw), n))
}

fn last_lines(text: &str, n: usize) -> String {
    let mut out = String::new();
    let mut esc = false;
    for ch in text.chars() {
        match ch {
            '\x1b' => esc = true,
            // An escape sequence ends with its first letter.
            c if esc => esc = !c.is_ascii_alphabetic() || c == '[',
            '\n' | '\t' => out.push(ch),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    let lines: Vec<&str> = out.lines().collect();
    let mut tail = lines[lines.len().saturating_sub(n)..]
        .iter()
        .map(|l| l.chars().take(500).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n");
    tail.truncate(tail.floor_char_boundary(64 * 1024));
    tail
}

async fn summarize(c: &Conn, p: &Package) -> Value {
    let mut cache: BTreeMap<&str, Result<Value, String>> = BTreeMap::new();
    let mut error = None;
    let mut items = vec![];
    for s in &p.summary {
        if !cache.contains_key(s.get.as_str()) {
            let r = get_json(c, p, &s.get).await;
            if let Err(e) = &r {
                error.get_or_insert_with(|| e.clone());
            }
            cache.insert(&s.get, r);
        }
        let (value, alert) = match &cache[s.get.as_str()] {
            Ok(a) => s.read(a),
            Err(_) => (Value::Null, s.read(&Value::Null).1),
        };
        items.push(json!({ "label": s.label, "value": scalar(Some(&value)), "format": s.format, "alert": alert, "message": s.alert }));
    }
    json!({ "id": c.id, "name": c.name, "package": c.package, "icon": p.icon, "error": error, "items": items })
}

/// Fetches what a page shows and turns it into plain values for the panel.
async fn render(c: &Conn, i: &Installed, p: &Package, page: &package::Page) -> Value {
    let mut cache: BTreeMap<&str, Result<Value, String>> = BTreeMap::new();
    let mut logs: Vec<Result<String, String>> = vec![];
    for b in &page.blocks {
        let get = match b {
            Block::Stats { get, .. } | Block::Table { get, .. } | Block::Counts { get, .. } => get.as_str(),
            Block::Log { get, lines, .. } => {
                logs.push(get_log(c, p, get, usize::from(*lines)).await);
                continue;
            }
            _ => continue,
        };
        if !cache.contains_key(get) {
            let r = get_json(c, p, get).await;
            cache.insert(get, r);
        }
    }
    let fmt = |f: Format| serde_json::to_value(f).unwrap_or(Value::Null);
    let mut logs = logs.into_iter();
    let blocks: Vec<Value> = page
        .blocks
        .iter()
        .map(|b| {
            let answer = match b {
                Block::Stats { get, .. } | Block::Table { get, .. } | Block::Counts { get, .. } => match &cache[get.as_str()] {
                    Ok(v) => Some(v),
                    Err(e) => return json!({ "type": "error", "error": e }),
                },
                _ => None,
            };
            match b {
                Block::Stats { title, items, .. } => {
                    let a = answer.unwrap();
                    json!({ "type": "stats", "title": title, "items": items.iter().map(|f| {
                        let v = a.pointer(&f.field);
                        json!({ "label": f.label, "value": scalar(v), "format": fmt(f.format), "warn": f.warn_if.is_some() && v == f.warn_if.as_ref() })
                    }).collect::<Vec<_>>() })
                }
                Block::Table { title, items, filter, columns, row_actions, empty, .. } => {
                    let rows: Vec<Value> = list(answer.unwrap(), items)
                        .iter()
                        .filter(|r| filter.iter().all(|f| f.keep(r)))
                        .take(MAX_ROWS)
                        .map(|r| {
                            let actions: Vec<Value> = row_actions
                                .iter()
                                .filter(|ra| allowed(c, i, &ra.action))
                                .map(|ra| {
                                    let params = to_map(ra.params.iter().map(|(k, ptr)| (k.clone(), scalar(r.pointer(ptr)))));
                                    json!({ "action": ra.action, "params": params })
                                })
                                .collect();
                            json!({ "cells": columns.iter().map(|f| {
                                let v = r.pointer(&f.field);
                                json!({ "value": scalar(v), "warn": f.warn_if.is_some() && v == f.warn_if.as_ref() })
                            }).collect::<Vec<_>>(), "actions": actions })
                        })
                        .collect();
                    json!({ "type": "table", "title": title, "empty": empty,
                        "columns": columns.iter().map(|f| json!({ "label": f.label, "format": fmt(f.format) })).collect::<Vec<_>>(),
                        "rows": rows })
                }
                Block::Counts { title, items, filter, group, total, labels, .. } => {
                    let mut groups: BTreeMap<String, usize> = BTreeMap::new();
                    let mut n = 0;
                    for r in list(answer.unwrap(), items).iter().filter(|r| filter.iter().all(|f| f.keep(r))) {
                        n += 1;
                        let key = match r.pointer(group) {
                            Some(Value::String(s)) if labels.contains_key(s) => s.clone(),
                            _ => "other".into(),
                        };
                        *groups.entry(key).or_default() += 1;
                    }
                    let mut out: Vec<Value> = labels
                        .iter()
                        .map(|(k, l)| json!({ "label": l, "count": groups.get(k).copied().unwrap_or(0) }))
                        .collect();
                    if let Some(o) = groups.get("other") {
                        out.push(json!({ "label": null, "count": o }));
                    }
                    json!({ "type": "counts", "title": title, "total": { "label": total, "count": n }, "groups": out })
                }
                Block::Log { title, .. } => match logs.next() {
                    Some(Ok(text)) => json!({ "type": "log", "title": title, "text": text }),
                    Some(Err(e)) => json!({ "type": "error", "error": e }),
                    None => Value::Null,
                },
                Block::Buttons { actions } => {
                    json!({ "type": "buttons", "actions": actions.iter().filter(|a| allowed(c, i, a)).collect::<Vec<_>>() })
                }
                Block::Form { form } => {
                    if allowed(c, i, form) {
                        json!({ "type": "form", "form": form, "title": p.forms[form].title })
                    } else {
                        Value::Null
                    }
                }
            }
        })
        .filter(|v| !v.is_null())
        .collect();
    json!({ "blocks": blocks })
}

/// The action or form is on for this connection.
fn allowed(c: &Conn, i: &Installed, id: &str) -> bool {
    !c.readonly && !i.disabled.iter().any(|d| d == id)
}

/// Risk as it applies here: an admin can make a change action admin-only.
pub fn effective_risk(i: &Installed, id: &str, risk: Risk) -> Risk {
    if i.admin_only.iter().any(|a| a == id) {
        Risk::Admin
    } else {
        risk
    }
}

/// Checks a value against its parameter's kind.
fn check_param(name: &str, p: &package::Param, v: &Value) -> Result<Value, String> {
    let bad = || format!("{name}: not a valid value");
    Ok(match p.kind {
        ParamKind::Id => {
            let s = v.as_str().ok_or_else(bad)?;
            if s.is_empty() || s.len() > 128 || !s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            {
                return Err(bad());
            }
            v.clone()
        }
        ParamKind::EntityId => {
            let s = v.as_str().ok_or_else(bad)?;
            let ok = |x: &str| {
                !x.is_empty()
                    && x.bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
            };
            match s.split_once('.') {
                Some((d, o)) if s.len() <= 255 && ok(d) && ok(o) => v.clone(),
                _ => return Err(bad()),
            }
        }
        ParamKind::Number => {
            let n = v.as_f64().filter(|n| n.is_finite()).ok_or_else(bad)?;
            if p.min.is_some_and(|m| n < m) || p.max.is_some_and(|m| n > m) {
                return Err(format!(
                    "{name}: must be between {} and {}",
                    p.min.unwrap_or(f64::MIN),
                    p.max.unwrap_or(f64::MAX)
                ));
            }
            v.clone()
        }
        ParamKind::Bool => Value::Bool(v.as_bool().ok_or_else(bad)?),
        ParamKind::Text => {
            let s = v.as_str().ok_or_else(bad)?;
            if s.chars().count() > p.max_len.unwrap_or(500).min(2000) || s.chars().any(|c| c.is_control() && c != '\n')
            {
                return Err(bad());
            }
            v.clone()
        }
    })
}

fn fill_body(t: &Value, vals: &Map<String, Value>) -> Value {
    match t {
        Value::String(s) => s
            .strip_prefix('{')
            .and_then(|r| r.strip_suffix('}'))
            .and_then(|n| vals.get(n))
            .cloned()
            .unwrap_or_else(|| t.clone()),
        Value::Array(a) => Value::Array(a.iter().map(|x| fill_body(x, vals)).collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, x)| (k.clone(), fill_body(x, vals))).collect()),
        other => other.clone(),
    }
}

fn path_value(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// Runs one action with checked parameters.
/// Checks the parameters a person or a row gave against the action's kinds.
fn action_params(act: &package::Action, given: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    let mut vals = Map::new();
    for (name, spec) in &act.params {
        let v = given.get(name).ok_or_else(|| format!("{name} is missing"))?;
        vals.insert(name.clone(), check_param(name, spec, v)?);
    }
    if given.keys().any(|k| !act.params.contains_key(k)) {
        return Err("unexpected parameter".into());
    }
    Ok(vals)
}

/// Sends an action with checked parameters (see [`action_params`]).
async fn run_action(c: &Conn, p: &Package, id: &str, vals: &Map<String, Value>) -> Result<(), String> {
    let act = p.actions.get(id).ok_or("no such action")?;
    let mut path = act.request.path.clone();
    for name in package::placeholders(&act.request.path) {
        // Ids, entity ids and numbers only: letters, digits, - _ . and nothing that ends a segment.
        let v = path_value(&vals[name]);
        path = path.replace(&format!("{{{name}}}"), &v);
    }
    let body = act.request.body.as_ref().map(|b| fill_body(b, vals));
    let method = match act.request.method {
        package::Method::Post => reqwest::Method::POST,
        package::Method::Put => reqwest::Method::PUT,
        package::Method::Delete => reqwest::Method::DELETE,
        package::Method::Ws => {
            let mut cmd = body.unwrap_or_else(|| json!({}));
            cmd["type"] = json!(act.request.path);
            return net::ha_command(&target(c)?, &c.secret, cmd).await.map(|_| ());
        }
    };
    let (h, v) = auth_header(p, &c.secret)?;
    let (status, _) = net::send(&target(c)?, (&h, &v), method, &path, body.as_ref()).await?;
    if (200..300).contains(&status) {
        Ok(())
    } else {
        Err(format!("{} answered HTTP {status}.", p.name))
    }
}

fn field_ok(f: &package::FormField, v: &Value) -> bool {
    match f.kind {
        FieldKind::Bool => v.is_boolean(),
        FieldKind::Number => v
            .as_f64()
            .is_some_and(|n| n.is_finite() && f.min.is_none_or(|m| n >= m) && f.max.is_none_or(|m| n <= m)),
        FieldKind::Text => v
            .as_str()
            .is_some_and(|s| s.chars().count() <= 2000 && !s.chars().any(char::is_control)),
        FieldKind::Select => f.options.iter().any(|o| &o.value == v),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use package::Param;

    fn param(kind: ParamKind) -> Param {
        Param {
            kind,
            label: None,
            min: Some(1.0),
            max: Some(100.0),
            max_len: Some(5),
        }
    }

    #[test]
    fn params_are_checked_by_kind() {
        let ok = |k, v: Value| check_param("x", &param(k), &v).is_ok();
        assert!(ok(ParamKind::Id, json!("a1b2-c3_d")));
        for bad in [
            json!("../x"),
            json!("a/b"),
            json!("a b"),
            json!("a?b"),
            json!(""),
            json!(5),
        ] {
            assert!(!ok(ParamKind::Id, bad.clone()), "{bad}");
        }
        assert!(ok(ParamKind::EntityId, json!("light.living_room")));
        for bad in ["light", "light.", ".x", "Light.x", "light.x/y", "a.b.c"] {
            assert!(!ok(ParamKind::EntityId, json!(bad)), "{bad}");
        }
        assert!(ok(ParamKind::Number, json!(50)));
        assert!(!ok(ParamKind::Number, json!(101)));
        assert!(!ok(ParamKind::Number, json!("50")));
        assert!(ok(ParamKind::Text, json!("hi")));
        assert!(!ok(ParamKind::Text, json!("too long")));
        assert!(!ok(ParamKind::Text, json!("a\u{0}")));
    }

    #[test]
    fn body_templates() {
        let vals: Map<String, Value> = [("id".to_string(), json!("light.x")), ("b".to_string(), json!(40))]
            .into_iter()
            .collect();
        let t = json!({ "entity_id": "{id}", "brightness_pct": "{b}", "keep": "{other}", "list": ["{id}"] });
        assert_eq!(
            fill_body(&t, &vals),
            json!({ "entity_id": "light.x", "brightness_pct": 40, "keep": "{other}", "list": ["light.x"] })
        );
    }

    #[test]
    fn tokens_cant_break_the_header() {
        let p = Package::parse(official::get("jellyfin").unwrap().as_bytes()).unwrap();
        assert!(auth_header(&p, "0123456789abcdef0123456789abcdef").is_ok());
        for bad in ["", "a\"b", "a\r\nX-Evil: 1", "a b", "a\\b"] {
            assert!(auth_header(&p, bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn log_tail_without_colours() {
        let text = "one\n\x1b[32mtwo\x1b[0m\x07\nthree\n";
        assert_eq!(last_lines(text, 2), "two\nthree");
        assert_eq!(last_lines(text, 10), "one\ntwo\nthree");
    }

    #[test]
    fn scalars_only() {
        assert_eq!(scalar(Some(&json!({ "secret": 1 }))), Value::Null);
        assert_eq!(scalar(Some(&json!("a\u{7}b"))), json!("ab"));
        assert_eq!(scalar(Some(&json!(3))), json!(3));
    }
}
