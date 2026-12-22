//! Network discovery: finds the other devices on this machine's LAN, works out what they are and
//! how they are connected, and keeps the result for the panel's network map.

mod dns;
pub mod local_name;
mod model;
mod oui;
pub mod scan;
mod snmp;

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use axum::{Json, extract::State, http::StatusCode, response::IntoResponse};
use serde::{Deserialize, Serialize};
use tokio::sync::{Notify, RwLock};

use crate::{
    AppState,
    error::{AppError, AppResult},
};
pub use model::{Device, Kind, Link};
use model::{Observed, Via};
pub use oui::normalize_mac;
use scan::Subnet;

/// This machine's own addresses on its home networks.
pub fn own_addresses() -> Vec<std::net::Ipv4Addr> {
    scan::local_subnets().iter().map(|s| s.addr).collect()
}

/// Forget devices that have not been seen for this long.
const FORGET_AFTER_SECS: u64 = 30 * 24 * 3600;

/// `[discovery]` in nexus.toml.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiscoveryConfig {
    /// Scan the local network for other devices.
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Minutes between automatic scans. 0 scans only when asked from the panel.
    #[serde(default = "default_interval")]
    pub interval_minutes: u64,
    /// SNMP v2c communities to try, for switches and routers that allow it.
    #[serde(default = "default_communities")]
    pub snmp_communities: Vec<String>,
    /// Networks to scan, like "192.168.1.0/24". Empty means the LANs this machine is on.
    #[serde(default)]
    pub subnets: Vec<String>,
}

impl Default for DiscoveryConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            interval_minutes: default_interval(),
            snmp_communities: default_communities(),
            subnets: Vec::new(),
        }
    }
}

impl DiscoveryConfig {
    pub fn validate(&self) -> anyhow::Result<()> {
        for s in &self.subnets {
            match scan::parse_cidr(s) {
                Some((ip, prefix)) if ip.is_private() && prefix >= 16 => {}
                Some(_) => anyhow::bail!("discovery.subnets: \"{s}\" must be a private network of /16 or smaller"),
                None => anyhow::bail!("discovery.subnets: \"{s}\" is not like 192.168.1.0/24"),
            }
        }
        Ok(())
    }
}

fn yes() -> bool {
    true
}
fn default_interval() -> u64 {
    15
}
fn default_communities() -> Vec<String> {
    vec!["public".into()]
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NetworkMap {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub scanning: bool,
    /// Unix seconds when the last scan finished.
    pub last_scan: Option<u64>,
    pub duration_ms: Option<u64>,
    pub error: Option<String>,
    #[serde(default)]
    pub subnets: Vec<Subnet>,
    pub gateway: Option<String>,
    #[serde(default)]
    pub devices: Vec<Device>,
    #[serde(default)]
    pub links: Vec<Link>,
}

impl<'de> Deserialize<'de> for Subnet {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Raw {
            interface: String,
            cidr: String,
        }
        let r = Raw::deserialize(d)?;
        let (ip, prefix) = scan::parse_cidr(&r.cidr).ok_or_else(|| serde::de::Error::custom("bad cidr"))?;
        Ok(Subnet::new(&r.interface, ip, prefix, None))
    }
}

pub struct Discovery {
    cfg: DiscoveryConfig,
    path: PathBuf,
    map: RwLock<NetworkMap>,
    running: AtomicBool,
    wake: Notify,
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl Discovery {
    /// Loads the last map from disk and, if enabled, starts the background scanner.
    pub fn start(cfg: DiscoveryConfig, data_dir: &std::path::Path) -> Arc<Self> {
        let path = data_dir.join("network.json");
        let mut map: NetworkMap = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        map.enabled = cfg.enabled;
        map.scanning = false;
        let this = Arc::new(Self {
            cfg,
            path,
            map: RwLock::new(map),
            running: AtomicBool::new(false),
            wake: Notify::new(),
        });
        if this.cfg.enabled {
            let me = this.clone();
            tokio::spawn(async move { me.scheduler().await });
        }
        this
    }

    async fn scheduler(self: Arc<Self>) {
        // Let the agent come up first.
        tokio::time::sleep(Duration::from_secs(3)).await;
        loop {
            self.scan_once().await;
            let interval = self.cfg.interval_minutes;
            if interval == 0 {
                self.wake.notified().await;
            } else {
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_secs(interval * 60)) => {}
                    _ = self.wake.notified() => {}
                }
            }
        }
    }

    fn subnets(&self) -> Vec<Subnet> {
        let local = scan::local_subnets();
        if self.cfg.subnets.is_empty() {
            return local;
        }
        self.cfg
            .subnets
            .iter()
            .filter_map(|s| scan::parse_cidr(s))
            .map(|(ip, prefix)| {
                // Keep our own address if we sit in that network, so we don't probe ourselves.
                local
                    .iter()
                    .find(|l| Subnet::new("", ip, prefix, None).contains(l.addr) && l.prefix <= prefix)
                    .map(|l| Subnet::new(&l.interface, l.addr, prefix, l.mac.clone()))
                    .unwrap_or_else(|| Subnet::new("", ip, prefix, None))
            })
            .collect()
    }

    async fn scan_once(&self) {
        if self.running.swap(true, Ordering::SeqCst) {
            return;
        }
        self.map.write().await.scanning = true;
        let started = std::time::Instant::now();
        let subnets = self.subnets();
        let result = if subnets.is_empty() {
            Err("This machine is not on a private IPv4 network that can be scanned.".to_string())
        } else {
            Ok(scan::run(subnets, &self.cfg.snmp_communities).await)
        };
        let duration = started.elapsed().as_millis() as u64;

        let mut map = self.map.write().await;
        map.scanning = false;
        map.last_scan = Some(now());
        map.duration_ms = Some(duration);
        match result {
            Ok(r) => {
                let found = r.hosts.len();
                *map = merge(std::mem::take(&mut *map), r, now());
                map.duration_ms = Some(duration);
                tracing::info!("network scan: {found} devices in {duration} ms");
            }
            Err(e) => map.error = Some(e),
        }
        let snapshot = serde_json::to_vec(&*map);
        drop(map);
        if let Ok(bytes) = snapshot {
            let tmp = self.path.with_extension("json.tmp");
            if tokio::fs::write(&tmp, bytes).await.is_ok() {
                let _ = tokio::fs::rename(&tmp, &self.path).await;
            }
        }
        self.running.store(false, Ordering::SeqCst);
    }
}

/// Folds a fresh scan into the previous map: keeps first-seen times and remembers devices that
/// went away (shown offline, at their last known place) until they are a month old.
fn merge(prev: NetworkMap, r: scan::ScanResult, now: u64) -> NetworkMap {
    let old: HashMap<String, Device> = prev.devices.into_iter().map(|d| (d.id.clone(), d)).collect();
    let old_by_ip: HashMap<std::net::Ipv4Addr, String> = old.values().map(|d| (d.ip, d.id.clone())).collect();
    let mut snmp = HashMap::new();
    let mut devices: Vec<Device> = Vec::new();

    let mk = |id: String, o: &Observed, is_gateway: bool, prev: Option<&Device>| {
        let ip = o.ip.expect("observed host has an ip");
        let vendor = model::vendor_of(o.mac.as_deref());
        let randomized = o.mac.as_deref().is_some_and(oui::is_randomized);
        let kind = model::classify(o, vendor.as_deref(), is_gateway, randomized);
        let mdns = o.mdns.clone().unwrap_or_default();
        Device {
            id,
            ip,
            mac: o.mac.clone(),
            vendor,
            randomized_mac: randomized,
            name: model::best_name(o).or_else(|| prev.and_then(|p| p.name.clone())),
            hostname: o
                .rdns
                .clone()
                .or(mdns.hostname.map(|h| format!("{h}.local")))
                .or_else(|| prev.and_then(|p| p.hostname.clone())),
            kind,
            model: mdns.model,
            description: o.snmp.as_ref().and_then(|s| s.sys_descr.clone()),
            services: mdns.services,
            ports: o.ports.clone(),
            rtt_ms: o.rtt_ms,
            is_self: false,
            is_gateway,
            nexus: o.ports.contains(&model::NEXUS_PORT),
            snmp: o.snmp.is_some(),
            online: true,
            first_seen: prev.map_or(now, |p| p.first_seen),
            last_seen: now,
        }
    };

    let mut hosts: Vec<_> = r.hosts.into_iter().collect();
    hosts.sort_by_key(|(ip, _)| *ip);
    for (ip, o) in &hosts {
        let id = model::device_id(*ip, o.mac.as_deref());
        // A device first seen without a MAC keeps its history once the MAC shows up.
        let prev = old
            .get(&id)
            .or_else(|| old_by_ip.get(ip).and_then(|i| old.get(i)).filter(|p| p.mac.is_none()));
        let d = mk(id.clone(), o, Some(*ip) == r.gateway, prev);
        if let Some(f) = &o.snmp {
            snmp.insert(id.clone(), f.clone());
        }
        devices.push(d);
    }

    // This machine.
    for s in &r.subnets {
        let id = model::device_id(s.addr, s.mac.as_deref());
        if devices.iter().any(|d| d.id == id) {
            continue;
        }
        let host = sysinfo::System::host_name().ok();
        devices.push(Device {
            id: id.clone(),
            ip: s.addr,
            mac: s.mac.clone(),
            vendor: model::vendor_of(s.mac.as_deref()),
            randomized_mac: false,
            name: host.clone(),
            hostname: host,
            kind: Kind::Server,
            model: None,
            description: None,
            services: vec![],
            ports: vec![model::NEXUS_PORT],
            rtt_ms: Some(0.0),
            is_self: true,
            is_gateway: false,
            nexus: true,
            snmp: false,
            online: true,
            first_seen: old.get(&id).map_or(now, |p| p.first_seen),
            last_seen: now,
        });
    }

    let gateway = r
        .gateway
        .and_then(|g| devices.iter().find(|d| d.ip == g))
        .map(|d| d.id.clone());
    let mut links = model::build_links(&devices, &snmp, gateway.as_deref());

    // Devices that went away stay on the map, offline, where they were last seen.
    let present: std::collections::HashSet<String> = devices.iter().map(|d| d.id.clone()).collect();
    let present_ips: std::collections::HashSet<_> = devices.iter().map(|d| d.ip).collect();
    for (id, mut d) in old {
        if present.contains(&id) || now.saturating_sub(d.last_seen) > FORGET_AFTER_SECS || d.is_self {
            continue;
        }
        // Same address now used by a different device without a MAC: the old entry is stale.
        if d.mac.is_none() && present_ips.contains(&d.ip) {
            continue;
        }
        d.online = false;
        d.rtt_ms = None;
        let parent = prev
            .links
            .iter()
            .find(|l| l.to == id && present.contains(&l.from))
            .cloned()
            .or_else(|| {
                gateway.as_ref().map(|g| Link {
                    from: g.clone(),
                    to: id.clone(),
                    via: Via::Assumed,
                    port: None,
                })
            });
        links.extend(parent);
        devices.push(d);
    }

    NetworkMap {
        enabled: prev.enabled,
        scanning: false,
        last_scan: Some(now),
        duration_ms: None,
        error: None,
        subnets: r.subnets,
        gateway,
        devices,
        links,
    }
}

impl Discovery {
    /// The last map, for new-device alerts.
    pub async fn map(&self) -> NetworkMap {
        self.map.read().await.clone()
    }

    /// Devices of the last scan, for other features that look for specific services.
    pub async fn devices(&self) -> Vec<model::Device> {
        self.map.read().await.devices.clone()
    }
}

/// This machine's LANs as (own address, prefix length), for Wake-on-LAN.
pub fn local_networks() -> Vec<(std::net::Ipv4Addr, u8)> {
    scan::local_subnets().into_iter().map(|s| (s.addr, s.prefix)).collect()
}

// ---------------------------------------------------------------------------------------------
// HTTP

pub async fn get_map(State(state): State<AppState>) -> Json<NetworkMap> {
    let mut m = state.discovery.map.read().await.clone();
    m.scanning = state.discovery.running.load(Ordering::SeqCst);
    Json(m)
}

pub async fn start_scan(State(state): State<AppState>) -> AppResult<impl IntoResponse> {
    let d = &state.discovery;
    if !d.cfg.enabled {
        return Err(AppError::forbidden(
            "Network discovery is turned off on this machine. Set [discovery] enabled = true in nexus.toml.",
        ));
    }
    if !d.running.load(Ordering::SeqCst) {
        // Mark it now so the panel's next poll already shows the scan.
        d.map.write().await.scanning = true;
        d.wake.notify_one();
    }
    Ok((StatusCode::ACCEPTED, Json(serde_json::json!({ "scanning": true }))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    fn obs(ip: u8, mac: &str, ports: &[u16]) -> (Ipv4Addr, Observed) {
        let ip = Ipv4Addr::new(192, 168, 1, ip);
        (
            ip,
            Observed {
                ip: Some(ip),
                mac: Some(mac.into()),
                ports: ports.to_vec(),
                ..Default::default()
            },
        )
    }

    fn result(hosts: Vec<(Ipv4Addr, Observed)>) -> scan::ScanResult {
        scan::ScanResult {
            subnets: vec![Subnet::new(
                "eth0",
                Ipv4Addr::new(192, 168, 1, 20),
                24,
                Some("dc:a6:32:00:00:01".into()),
            )],
            gateway: Some(Ipv4Addr::new(192, 168, 1, 1)),
            hosts: hosts.into_iter().collect(),
        }
    }

    #[test]
    fn merge_tracks_devices_over_time() {
        let first = merge(
            NetworkMap::default(),
            result(vec![
                obs(1, "3c:a6:2f:00:00:01", &[53, 80]),
                obs(30, "00:11:32:00:00:02", &[5000, 5001]),
            ]),
            1000,
        );
        assert_eq!(first.devices.len(), 3, "gateway, NAS and this machine");
        assert_eq!(first.gateway.as_deref(), Some("3c:a6:2f:00:00:01"));
        let nas = first.devices.iter().find(|d| d.ip.octets()[3] == 30).unwrap();
        assert_eq!((nas.kind, nas.vendor.as_deref()), (Kind::Nas, Some("Synology")));
        assert!(first.devices.iter().any(|d| d.is_self && d.nexus));
        assert_eq!(first.links.len(), 2);

        // The NAS goes away: it stays on the map, offline, still under the router.
        let second = merge(first, result(vec![obs(1, "3c:a6:2f:00:00:01", &[53, 80])]), 2000);
        let nas = second.devices.iter().find(|d| d.id == "00:11:32:00:00:02").unwrap();
        assert!(!nas.online);
        assert_eq!(nas.first_seen, 1000);
        assert!(
            second
                .links
                .iter()
                .any(|l| l.to == nas.id && l.from == "3c:a6:2f:00:00:01")
        );

        // A month later it is forgotten.
        let later = merge(
            second,
            result(vec![obs(1, "3c:a6:2f:00:00:01", &[53])]),
            2000 + FORGET_AFTER_SECS + 10,
        );
        assert!(later.devices.iter().all(|d| d.id != "00:11:32:00:00:02"));
    }

    #[test]
    fn config_defaults_and_validation() {
        let c = DiscoveryConfig::default();
        assert!(c.enabled && c.interval_minutes == 15);
        let bad = DiscoveryConfig {
            subnets: vec!["8.8.8.0/24".into()],
            ..Default::default()
        };
        assert!(bad.validate().is_err());
        let ok = DiscoveryConfig {
            subnets: vec!["192.168.10.0/24".into()],
            ..Default::default()
        };
        assert!(ok.validate().is_ok());
    }
}
