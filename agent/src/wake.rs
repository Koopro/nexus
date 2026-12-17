//! Wake-on-LAN.
//!
//! Every node can send magic packets on the LANs it sits on (`POST /api/v1/wake`). A sleeping
//! device only hears a broadcast on its own network, so the hub picks a node in the device's
//! network to send from: the one whose network map knows the MAC, else one with an address in
//! the device's subnet, else itself. The hub also keeps a list of devices to wake
//! (`data_dir/wake.json`) and wakes them on a weekly schedule.

use std::{
    collections::HashMap,
    net::{IpAddr, Ipv4Addr},
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    Json, Router,
    extract::{Path, State},
    routing::{get, post, put},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::RwLock;

use crate::{
    AppState,
    error::{AppError, AppResult},
    nodes::LOCAL,
};

/// The usual Wake-on-LAN port ("discard"); some devices want 7.
pub const DEFAULT_PORT: u16 = 9;
const DAY: i64 = 86_400;
/// A scheduled wake still fires if the hub notices it this many minutes late.
const GRACE_MINUTES: u32 = 3;

// ---------------------------------------------------------------------------------------------
// Magic packets

pub fn parse_mac(s: &str) -> Option<[u8; 6]> {
    let norm = crate::discovery::normalize_mac(s)?;
    let mut out = [0u8; 6];
    for (i, part) in norm.split(':').enumerate() {
        out[i] = u8::from_str_radix(part, 16).ok()?;
    }
    Some(out)
}

/// Six 0xFF bytes, then the MAC sixteen times.
pub fn magic_packet(mac: &[u8; 6]) -> [u8; 102] {
    let mut p = [0xFFu8; 102];
    for i in 0..16 {
        p[6 + i * 6..12 + i * 6].copy_from_slice(mac);
    }
    p
}

fn mask(prefix: u8) -> u32 {
    if prefix == 0 {
        0
    } else {
        u32::MAX << (32 - u32::from(prefix.min(32)))
    }
}

fn broadcast(addr: Ipv4Addr, prefix: u8) -> Ipv4Addr {
    if prefix >= 31 {
        return addr;
    }
    Ipv4Addr::from(u32::from(addr) | !mask(prefix))
}

fn same_net(a: Ipv4Addr, prefix: u8, b: Ipv4Addr) -> bool {
    u32::from(a) & mask(prefix) == u32::from(b) & mask(prefix)
}

fn parse_cidr(s: &str) -> Option<(Ipv4Addr, u8)> {
    let (ip, p) = s.split_once('/')?;
    let p: u8 = p.parse().ok()?;
    (p <= 32).then_some((ip.parse().ok()?, p))
}

/// Sends the magic packet from this machine: on the LAN that holds `ip` if we sit in it, else on
/// every LAN we sit in. Each goes to the subnet's broadcast and to 255.255.255.255, three times,
/// from a socket bound to our address there so it leaves on the right interface.
pub async fn send_local(mac: [u8; 6], ip: Option<Ipv4Addr>, port: u16) -> anyhow::Result<Vec<String>> {
    let nets = crate::discovery::local_networks();
    let chosen: Vec<(Ipv4Addr, u8)> = match ip {
        Some(ip) => {
            let m: Vec<_> = nets.iter().copied().filter(|(a, p)| same_net(*a, *p, ip)).collect();
            if m.is_empty() { nets } else { m }
        }
        None => nets,
    };
    tokio::task::spawn_blocking(move || send_blocking(&magic_packet(&mac), &chosen, port)).await?
}

fn send_blocking(packet: &[u8], nets: &[(Ipv4Addr, u8)], port: u16) -> anyhow::Result<Vec<String>> {
    use std::net::UdpSocket;
    let mut sent: Vec<String> = Vec::new();
    let mut errors: Vec<String> = Vec::new();
    let fire = |sock: &UdpSocket, dst: Ipv4Addr, sent: &mut Vec<String>, errors: &mut Vec<String>| {
        let mut ok = false;
        for _ in 0..3 {
            match sock.send_to(packet, (dst, port)) {
                Ok(_) => ok = true,
                Err(e) => errors.push(format!("{dst}: {e}")),
            }
        }
        let label = format!("{dst}:{port}");
        if ok && !sent.contains(&label) {
            sent.push(label);
        }
    };
    for (addr, prefix) in nets {
        match UdpSocket::bind((*addr, 0)).and_then(|s| s.set_broadcast(true).map(|_| s)) {
            Ok(sock) => {
                fire(&sock, broadcast(*addr, *prefix), &mut sent, &mut errors);
                fire(&sock, Ipv4Addr::BROADCAST, &mut sent, &mut errors);
            }
            Err(e) => errors.push(format!("{addr}: {e}")),
        }
    }
    if sent.is_empty() {
        // No LAN found (or binding failed): let the system pick the interface.
        let sock = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
        sock.set_broadcast(true)?;
        fire(&sock, Ipv4Addr::BROADCAST, &mut sent, &mut errors);
    }
    if sent.is_empty() {
        anyhow::bail!("could not send the wake packet: {}", errors.join("; "));
    }
    Ok(sent)
}

#[derive(Debug, Deserialize)]
pub struct WakeRequest {
    mac: String,
    #[serde(default)]
    ip: Option<Ipv4Addr>,
    #[serde(default)]
    port: Option<u16>,
}

/// `POST /api/v1/wake` on every node.
pub async fn wake_here(Json(r): Json<WakeRequest>) -> AppResult<Json<Value>> {
    let mac = parse_mac(&r.mac).ok_or_else(|| AppError::bad_request("not a MAC address like aa:bb:cc:dd:ee:ff"))?;
    let port = r.port.filter(|p| *p != 0).unwrap_or(DEFAULT_PORT);
    let sent = send_local(mac, r.ip, port).await?;
    tracing::info!(mac = %r.mac, ?sent, "sent Wake-on-LAN packet");
    Ok(Json(json!({ "ok": true, "sent": sent })))
}

// ---------------------------------------------------------------------------------------------
// Saved devices and schedules (hub)

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Target {
    #[serde(default)]
    pub id: String,
    pub name: String,
    pub mac: String,
    /// Last known address; helps pick the network to send on.
    #[serde(default)]
    pub ip: Option<Ipv4Addr>,
    /// Machine to send from. Empty picks one in the device's network.
    #[serde(default)]
    pub via: Option<String>,
    /// The Nexus machine this device is, so its page can wake it.
    #[serde(default)]
    pub node: Option<String>,
    #[serde(default = "default_port")]
    pub port: u16,
    #[serde(default)]
    pub schedule: Option<WakeSchedule>,
}

fn default_port() -> u16 {
    DEFAULT_PORT
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WakeSchedule {
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Weekdays, 0 = Monday.
    pub days: Vec<u8>,
    /// Minutes after midnight, in the time zone `utc_offset` minutes east of UTC.
    pub minute: u32,
    #[serde(default)]
    pub utc_offset: i32,
}

fn yes() -> bool {
    true
}

impl WakeSchedule {
    /// A key for the scheduled time that is due at `now`, so each one fires once.
    fn due(&self, now: i64) -> Option<i64> {
        if !self.enabled {
            return None;
        }
        let local = now + i64::from(self.utc_offset) * 60;
        let day = local.div_euclid(DAY);
        let minute = (local.rem_euclid(DAY) / 60) as u32;
        // 1970-01-01 was a Thursday, so Monday = 0 is (day + 3) mod 7.
        let weekday = (day + 3).rem_euclid(7) as u8;
        (self.days.contains(&weekday) && (self.minute..self.minute + GRACE_MINUTES).contains(&minute))
            .then(|| day * 1440 + i64::from(self.minute))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LastWake {
    pub at: i64,
    pub ok: bool,
    /// Name of the machine that sent it.
    pub via: Option<String>,
    pub message: Option<String>,
    #[serde(default)]
    pub scheduled: bool,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Store {
    #[serde(default)]
    targets: Vec<Target>,
    #[serde(default)]
    last: HashMap<String, LastWake>,
}

pub struct Wake {
    path: PathBuf,
    store: RwLock<Store>,
    /// Target id → key of the last scheduled wake that fired.
    fired: Mutex<HashMap<String, i64>>,
}

fn now() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

impl Wake {
    pub fn load(data_dir: &std::path::Path) -> anyhow::Result<Arc<Self>> {
        let path = data_dir.join("wake.json");
        let store = match std::fs::read_to_string(&path) {
            Ok(s) => serde_json::from_str(&s)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Store::default(),
            Err(e) => return Err(e.into()),
        };
        Ok(Arc::new(Self {
            path,
            store: RwLock::new(store),
            fired: Mutex::default(),
        }))
    }

    async fn save(&self, store: &Store) -> anyhow::Result<()> {
        if let Some(dir) = self.path.parent() {
            tokio::fs::create_dir_all(dir).await?;
        }
        let tmp = self.path.with_extension("json.tmp");
        tokio::fs::write(&tmp, serde_json::to_vec_pretty(store)?).await?;
        tokio::fs::rename(&tmp, &self.path).await?;
        Ok(())
    }

    /// Checks the schedules twice a minute. Runs on the hub.
    pub fn start(state: AppState) {
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(20)).await;
                let t = now();
                let due: Vec<Target> = {
                    let store = state.wake.store.read().await;
                    let mut fired = state.wake.fired.lock().unwrap();
                    store
                        .targets
                        .iter()
                        .filter(|x| {
                            let Some(key) = x.schedule.as_ref().and_then(|s| s.due(t)) else {
                                return false;
                            };
                            fired.insert(x.id.clone(), key) != Some(key)
                        })
                        .cloned()
                        .collect()
                };
                for target in due {
                    tracing::info!(name = %target.name, "scheduled Wake-on-LAN");
                    let st = state.clone();
                    tokio::spawn(async move {
                        wake_target(&st, &target, true).await;
                    });
                }
            }
        });
    }
}

impl Target {
    fn validate(&mut self, nodes: &[String]) -> Result<(), String> {
        self.name = self.name.trim().into();
        if self.name.is_empty() || self.name.chars().count() > 80 {
            return Err("name is required (at most 80 characters)".into());
        }
        self.mac = crate::discovery::normalize_mac(&self.mac).ok_or("not a MAC address like aa:bb:cc:dd:ee:ff")?;
        if self.port == 0 {
            self.port = DEFAULT_PORT;
        }
        self.via = self.via.take().filter(|v| !v.is_empty() && v != "auto");
        if let Some(v) = &self.via
            && !nodes.contains(v)
        {
            return Err(format!("unknown machine {v}"));
        }
        self.node = self.node.take().filter(|v| !v.is_empty());
        if let Some(s) = &mut self.schedule {
            s.days.sort_unstable();
            s.days.dedup();
            if s.days.is_empty() || s.days.iter().any(|d| *d > 6) {
                return Err("pick at least one weekday".into());
            }
            if s.minute >= 24 * 60 {
                return Err("time must be within the day".into());
            }
            if s.utc_offset.abs() > 14 * 60 {
                return Err("bad time zone offset".into());
            }
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------
// Picking the machine to send from

#[derive(Debug, Default, Deserialize)]
struct MapLite {
    #[serde(default)]
    subnets: Vec<SubnetLite>,
    #[serde(default)]
    devices: Vec<DeviceLite>,
}
#[derive(Debug, Deserialize)]
struct SubnetLite {
    cidr: String,
}
#[derive(Debug, Deserialize)]
struct DeviceLite {
    ip: Ipv4Addr,
    mac: Option<String>,
    #[serde(default)]
    last_seen: u64,
    #[serde(default)]
    is_self: bool,
}

struct Seen {
    node: String,
    name: String,
    map: MapLite,
}

/// Network maps of every machine that answers within a few seconds.
async fn maps(state: &AppState) -> Vec<Seen> {
    let mut out = vec![Seen {
        node: LOCAL.into(),
        name: state.cfg.display_name(),
        map: MapLite {
            subnets: crate::discovery::local_networks()
                .into_iter()
                .map(|(a, p)| SubnetLite {
                    cidr: format!("{a}/{p}"),
                })
                .collect(),
            devices: state
                .discovery
                .devices()
                .await
                .into_iter()
                .map(|d| DeviceLite {
                    ip: d.ip,
                    mac: d.mac,
                    last_seen: d.last_seen,
                    is_self: d.is_self,
                })
                .collect(),
        },
    }];
    let nodes = state.registry.all().await;
    let fetches = nodes.into_iter().map(|n| async move {
        let res = state
            .http
            .get(format!("{}/api/v1/network", n.url))
            .bearer_auth(&n.token)
            .timeout(Duration::from_secs(4))
            .send()
            .await
            .ok()?
            .error_for_status()
            .ok()?;
        let map: MapLite = res.json().await.ok()?;
        Some(Seen {
            node: n.id,
            name: n.name,
            map,
        })
    });
    out.extend(futures_util::future::join_all(fetches).await.into_iter().flatten());
    out
}

/// The machine to send from: where the MAC was seen last, else one in the device's subnet.
fn pick(seen: &[Seen], mac: &str, ip: Option<Ipv4Addr>) -> Option<usize> {
    let by_mac = seen
        .iter()
        .enumerate()
        .filter_map(|(i, s)| {
            s.map
                .devices
                .iter()
                .filter(|d| d.mac.as_deref() == Some(mac) && !d.is_self)
                .map(|d| d.last_seen)
                .max()
                .map(|t| (i, t))
        })
        .max_by_key(|(_, t)| *t)
        .map(|(i, _)| i);
    by_mac.or_else(|| {
        let ip = ip?;
        seen.iter().position(|s| {
            s.map
                .subnets
                .iter()
                .filter_map(|n| parse_cidr(&n.cidr))
                .any(|(a, p)| same_net(a, p, ip))
        })
    })
}

/// MAC and address of a Nexus machine, from any network map that saw its address.
async fn find_node_device(state: &AppState, node_id: &str) -> Option<(String, Ipv4Addr)> {
    let node = state.registry.get(node_id).await?;
    let url = reqwest::Url::parse(&node.url).ok()?;
    let host = url.host_str()?.trim_matches(['[', ']']).to_string();
    let ips: Vec<Ipv4Addr> = match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(v4)) => vec![v4],
        Ok(IpAddr::V6(_)) => vec![],
        Err(_) => tokio::net::lookup_host((host.as_str(), 0))
            .await
            .map(|it| {
                it.filter_map(|a| match a.ip() {
                    IpAddr::V4(v) => Some(v),
                    IpAddr::V6(_) => None,
                })
                .collect()
            })
            .unwrap_or_default(),
    };
    let seen = maps(state).await;
    seen.iter()
        .flat_map(|s| s.map.devices.iter())
        .filter(|d| ips.contains(&d.ip))
        .filter_map(|d| d.mac.clone().map(|m| (d.last_seen, m, d.ip)))
        .max_by_key(|(t, ..)| *t)
        .map(|(_, m, ip)| (m, ip))
}

/// Sends from the given machine, or picks one. Returns the name of the machine that sent it.
async fn send_via(
    state: &AppState,
    via: Option<&str>,
    mac: &str,
    ip: Option<Ipv4Addr>,
    port: u16,
) -> Result<(String, Vec<String>), String> {
    let mac_bytes = parse_mac(mac).ok_or("not a MAC address")?;
    let (node, name) = match via {
        Some(v) if v == LOCAL => (LOCAL.to_string(), state.cfg.display_name()),
        Some(v) => {
            let n = state
                .registry
                .get(v)
                .await
                .ok_or_else(|| format!("unknown machine {v}"))?;
            (n.id, n.name)
        }
        None => {
            let seen = maps(state).await;
            match pick(&seen, mac, ip) {
                Some(i) => (seen[i].node.clone(), seen[i].name.clone()),
                None => (LOCAL.to_string(), state.cfg.display_name()),
            }
        }
    };
    if node == LOCAL {
        let sent = send_local(mac_bytes, ip, port).await.map_err(|e| format!("{e:#}"))?;
        return Ok((name, sent));
    }
    let n = state.registry.get(&node).await.ok_or("machine was removed")?;
    let res = state
        .http
        .post(format!("{}/api/v1/wake", n.url))
        .bearer_auth(&n.token)
        .json(&json!({ "mac": mac, "ip": ip, "port": port }))
        .send()
        .await
        .map_err(|e| format!("{name} unreachable: {e}"))?;
    let status = res.status();
    let body: Value = res.json().await.unwrap_or(Value::Null);
    if !status.is_success() {
        let msg = body["error"].as_str().unwrap_or("request failed");
        return Err(format!("{name}: {msg} ({status})"));
    }
    let sent = body["sent"]
        .as_array()
        .map(|a| a.iter().filter_map(|s| s.as_str().map(String::from)).collect())
        .unwrap_or_default();
    Ok((name, sent))
}

async fn wake_target(state: &AppState, t: &Target, scheduled: bool) -> LastWake {
    let res = send_via(state, t.via.as_deref(), &t.mac, t.ip, t.port).await;
    let last = match res {
        Ok((via, _)) => LastWake {
            at: now(),
            ok: true,
            via: Some(via),
            message: None,
            scheduled,
        },
        Err(e) => {
            tracing::warn!(name = %t.name, "Wake-on-LAN failed: {e}");
            LastWake {
                at: now(),
                ok: false,
                via: None,
                message: Some(e),
                scheduled,
            }
        }
    };
    let mut store = state.wake.store.write().await;
    if store.targets.iter().any(|x| x.id == t.id) {
        store.last.insert(t.id.clone(), last.clone());
        if let Err(e) = state.wake.save(&store).await {
            tracing::warn!("saving wake.json: {e:#}");
        }
    }
    last
}

// ---------------------------------------------------------------------------------------------
// Hub HTTP

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/wake", get(list))
        .route("/api/wake/send", post(send_adhoc))
        .route("/api/wake/targets", post(create))
        .route("/api/wake/targets/{id}", put(update).delete(remove))
        .route("/api/wake/targets/{id}/send", post(send_target))
}

async fn node_ids(state: &AppState) -> Vec<String> {
    let mut ids = vec![LOCAL.to_string()];
    ids.extend(state.registry.all().await.into_iter().map(|n| n.id));
    ids
}

async fn list(State(state): State<AppState>) -> Json<Value> {
    let store = state.wake.store.read().await;
    Json(json!({ "targets": store.targets, "last": store.last }))
}

async fn create(State(state): State<AppState>, Json(mut t): Json<Target>) -> AppResult<Json<Target>> {
    t.validate(&node_ids(&state).await).map_err(AppError::bad_request)?;
    t.id = uuid::Uuid::new_v4().simple().to_string()[..12].to_string();
    let mut store = state.wake.store.write().await;
    store.targets.push(t.clone());
    state.wake.save(&store).await?;
    Ok(Json(t))
}

async fn update(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(mut t): Json<Target>,
) -> AppResult<Json<Target>> {
    t.validate(&node_ids(&state).await).map_err(AppError::bad_request)?;
    t.id = id.clone();
    let mut store = state.wake.store.write().await;
    let slot = store
        .targets
        .iter_mut()
        .find(|x| x.id == id)
        .ok_or_else(|| AppError::not_found("no such device"))?;
    *slot = t.clone();
    state.wake.save(&store).await?;
    state.wake.fired.lock().unwrap().remove(&id);
    Ok(Json(t))
}

async fn remove(State(state): State<AppState>, Path(id): Path<String>) -> AppResult<Json<Value>> {
    let mut store = state.wake.store.write().await;
    let before = store.targets.len();
    store.targets.retain(|x| x.id != id);
    if store.targets.len() == before {
        return Err(AppError::not_found("no such device"));
    }
    store.last.remove(&id);
    state.wake.save(&store).await?;
    Ok(Json(json!({ "ok": true })))
}

async fn send_target(State(state): State<AppState>, Path(id): Path<String>) -> AppResult<Json<LastWake>> {
    let t = state
        .wake
        .store
        .read()
        .await
        .targets
        .iter()
        .find(|x| x.id == id)
        .cloned()
        .ok_or_else(|| AppError::not_found("no such device"))?;
    let last = wake_target(&state, &t, false).await;
    if !last.ok {
        return Err(AppError::new(
            axum::http::StatusCode::BAD_GATEWAY,
            last.message.unwrap_or_default(),
        ));
    }
    Ok(Json(last))
}

#[derive(Debug, Deserialize)]
struct AdHoc {
    #[serde(default)]
    mac: Option<String>,
    #[serde(default)]
    ip: Option<Ipv4Addr>,
    #[serde(default)]
    via: Option<String>,
    /// Wake this Nexus machine; its MAC comes from the saved list or the network maps.
    #[serde(default)]
    node: Option<String>,
    #[serde(default)]
    port: Option<u16>,
}

/// `POST /api/wake/send`: wake a device from the network map, or a Nexus machine by id.
async fn send_adhoc(State(state): State<AppState>, Json(r): Json<AdHoc>) -> AppResult<Json<Value>> {
    if let Some(node) = r.node.as_deref().filter(|n| *n != LOCAL) {
        let saved = state
            .wake
            .store
            .read()
            .await
            .targets
            .iter()
            .find(|t| t.node.as_deref() == Some(node))
            .cloned();
        let target = match saved {
            Some(t) => t,
            None => {
                let n = state
                    .registry
                    .get(node)
                    .await
                    .ok_or_else(|| AppError::not_found("no such machine"))?;
                let (mac, ip) = find_node_device(&state, node).await.ok_or_else(|| {
                    AppError::new(
                        axum::http::StatusCode::UNPROCESSABLE_ENTITY,
                        "The MAC address of this machine is not known yet. Add it under Wake-on-LAN.",
                    )
                })?;
                // Remember it, so waking works after the network maps forget the machine.
                let t = Target {
                    id: uuid::Uuid::new_v4().simple().to_string()[..12].to_string(),
                    name: n.name,
                    mac,
                    ip: Some(ip),
                    via: None,
                    node: Some(node.to_string()),
                    port: DEFAULT_PORT,
                    schedule: None,
                };
                let mut store = state.wake.store.write().await;
                store.targets.push(t.clone());
                state.wake.save(&store).await?;
                t
            }
        };
        let last = wake_target(&state, &target, false).await;
        return match last.ok {
            true => Ok(Json(
                json!({ "ok": true, "via": last.via, "mac": target.mac, "target": target.id }),
            )),
            false => Err(AppError::new(
                axum::http::StatusCode::BAD_GATEWAY,
                last.message.unwrap_or_default(),
            )),
        };
    }

    let mac = r
        .mac
        .as_deref()
        .and_then(crate::discovery::normalize_mac)
        .ok_or_else(|| AppError::bad_request("not a MAC address like aa:bb:cc:dd:ee:ff"))?;
    let via = r.via.as_deref().filter(|v| !v.is_empty() && *v != "auto");
    let port = r.port.filter(|p| *p != 0).unwrap_or(DEFAULT_PORT);
    let (via, sent) = send_via(&state, via, &mac, r.ip, port)
        .await
        .map_err(|e| AppError::new(axum::http::StatusCode::BAD_GATEWAY, e))?;
    Ok(Json(json!({ "ok": true, "via": via, "mac": mac, "sent": sent })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn magic_packet_layout() {
        let mac = parse_mac("AA-BB-CC-DD-EE-01").unwrap();
        assert_eq!(mac, [0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0x01]);
        let p = magic_packet(&mac);
        assert!(p[..6].iter().all(|b| *b == 0xff));
        assert_eq!(&p[6..12], &mac);
        assert_eq!(&p[96..102], &mac);
        assert!(parse_mac("nope").is_none());
        assert!(parse_mac("ff:ff:ff:ff:ff:ff").is_none());
    }

    #[test]
    fn broadcast_addresses() {
        let a: Ipv4Addr = "192.168.1.20".parse().unwrap();
        assert_eq!(broadcast(a, 24), Ipv4Addr::new(192, 168, 1, 255));
        assert_eq!(broadcast(a, 23), Ipv4Addr::new(192, 168, 1, 255));
        assert_eq!(
            broadcast("10.0.5.1".parse().unwrap(), 16),
            Ipv4Addr::new(10, 0, 255, 255)
        );
        assert!(same_net(a, 24, "192.168.1.200".parse().unwrap()));
        assert!(!same_net(a, 24, "192.168.2.1".parse().unwrap()));
    }

    #[test]
    fn schedule_fires_once_in_its_minute() {
        // 2026-12-14 is a Monday. 07:30 local at UTC+1 is 06:30 UTC.
        let monday_0630_utc = 1_797_229_800; // 2026-12-14T06:30:00Z
        let s = WakeSchedule {
            enabled: true,
            days: vec![0],
            minute: 7 * 60 + 30,
            utc_offset: 60,
        };
        let key = s.due(monday_0630_utc).expect("due");
        assert_eq!(s.due(monday_0630_utc + 60), Some(key));
        assert_eq!(s.due(monday_0630_utc + 60 * GRACE_MINUTES as i64), None);
        assert_eq!(s.due(monday_0630_utc - 60), None);
        // Tuesday: not a chosen day.
        assert_eq!(s.due(monday_0630_utc + DAY), None);
        let off = WakeSchedule { enabled: false, ..s };
        assert_eq!(off.due(monday_0630_utc), None);
    }

    fn seen(node: &str, cidr: &str, devices: Vec<(&str, &str, u64)>) -> Seen {
        Seen {
            node: node.into(),
            name: node.into(),
            map: MapLite {
                subnets: vec![SubnetLite { cidr: cidr.into() }],
                devices: devices
                    .into_iter()
                    .map(|(ip, mac, t)| DeviceLite {
                        ip: ip.parse().unwrap(),
                        mac: Some(mac.into()),
                        last_seen: t,
                        is_self: false,
                    })
                    .collect(),
            },
        }
    }

    #[test]
    fn picks_the_machine_that_saw_the_device() {
        let all = vec![
            seen(
                "local",
                "192.168.1.0/24",
                vec![("192.168.1.9", "aa:aa:aa:aa:aa:01", 10)],
            ),
            seen("pi", "192.168.20.0/24", vec![("192.168.20.9", "aa:aa:aa:aa:aa:01", 50)]),
            seen("nas", "10.0.0.0/24", vec![]),
        ];
        // Seen by both: the most recent sighting wins.
        assert_eq!(pick(&all, "aa:aa:aa:aa:aa:01", None), Some(1));
        // Unknown MAC: the machine in the same subnet as the address.
        assert_eq!(
            pick(&all, "aa:aa:aa:aa:aa:02", Some("10.0.0.7".parse().unwrap())),
            Some(2)
        );
        assert_eq!(pick(&all, "aa:aa:aa:aa:aa:02", None), None);
    }
}
