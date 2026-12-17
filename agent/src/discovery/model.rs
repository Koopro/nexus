//! What a scan found, how each device is classified and how they connect.

use std::{
    collections::{HashMap, HashSet},
    net::Ipv4Addr,
};

use serde::{Deserialize, Serialize};

use super::{dns::MdnsHost, oui};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Router,
    Switch,
    AccessPoint,
    Nas,
    Server,
    Computer,
    Phone,
    Printer,
    Media,
    Iot,
    Camera,
    Virtual,
    #[default]
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Device {
    /// The MAC address when known (stable across DHCP changes), otherwise the IP.
    pub id: String,
    pub ip: Ipv4Addr,
    pub mac: Option<String>,
    pub vendor: Option<String>,
    #[serde(default)]
    pub randomized_mac: bool,
    /// Best name for people: mDNS instance, SNMP sysName, DNS, NetBIOS, mDNS host, in that order.
    pub name: Option<String>,
    pub hostname: Option<String>,
    pub kind: Kind,
    pub model: Option<String>,
    /// SNMP sysDescr, when the device answers SNMP.
    pub description: Option<String>,
    #[serde(default)]
    pub services: Vec<String>,
    #[serde(default)]
    pub ports: Vec<u16>,
    pub rtt_ms: Option<f32>,
    #[serde(default)]
    pub is_self: bool,
    #[serde(default)]
    pub is_gateway: bool,
    /// Runs a Nexus agent (port 8790 answers).
    #[serde(default)]
    pub nexus: bool,
    #[serde(default)]
    pub snmp: bool,
    pub online: bool,
    pub first_seen: u64,
    pub last_seen: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Via {
    /// The parent switch reported this neighbour over LLDP.
    Lldp,
    /// The parent switch learned this MAC on one of its ports.
    Fdb,
    /// No managed switch knew; drawn under the gateway.
    Assumed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    pub from: String,
    pub to: String,
    pub via: Via,
    /// Port on `from`, when a switch told us.
    pub port: Option<String>,
}

/// Everything learned about one address during a scan.
#[derive(Debug, Clone, Default)]
pub struct Observed {
    pub ip: Option<Ipv4Addr>,
    pub mac: Option<String>,
    pub rtt_ms: Option<f32>,
    pub ports: Vec<u16>,
    pub mdns: Option<MdnsHost>,
    pub rdns: Option<String>,
    pub netbios: Option<String>,
    pub snmp: Option<SnmpFacts>,
}

#[derive(Debug, Clone, Default)]
pub struct SnmpFacts {
    pub sys_name: Option<String>,
    pub sys_descr: Option<String>,
    pub forwarding: bool,
    pub bridge_ports: Option<i64>,
    /// (MAC, bridge port) from the forwarding database.
    pub fdb: Vec<(String, u32)>,
    pub lldp: Vec<LldpNeighbor>,
}

#[derive(Debug, Clone, Default)]
pub struct LldpNeighbor {
    pub local_port: u32,
    pub chassis_mac: Option<String>,
    pub sys_name: Option<String>,
}

pub const NEXUS_PORT: u16 = 8790;

fn has(v: &[String], any: &[&str]) -> bool {
    v.iter().any(|s| any.contains(&s.as_str()))
}

pub fn classify(o: &Observed, vendor: Option<&str>, is_gateway: bool, randomized: bool) -> Kind {
    if is_gateway {
        return Kind::Router;
    }
    let services = o.mdns.as_ref().map(|m| m.services.clone()).unwrap_or_default();
    let port = |p: u16| o.ports.contains(&p);
    let descr = o
        .snmp
        .as_ref()
        .and_then(|s| s.sys_descr.clone())
        .unwrap_or_default()
        .to_lowercase();

    if let Some(s) = &o.snmp {
        let bridge = s.bridge_ports.is_some_and(|n| n > 1) || !s.fdb.is_empty();
        if descr.contains("printer") || descr.contains("jetdirect") {
            return Kind::Printer;
        }
        if descr.contains("switch") || (bridge && !s.forwarding) {
            return Kind::Switch;
        }
        if s.forwarding && (descr.contains("router") || descr.contains("routeros") || descr.contains("edgeos")) {
            return Kind::Router;
        }
        if descr.contains("synology") || descr.contains("qnap") || descr.contains("truenas") {
            return Kind::Nas;
        }
    }
    let v = vendor.unwrap_or("");
    if has(
        &services,
        &["ipp", "ipps", "printer", "pdl-datastream", "scanner", "uscan"],
    ) || port(9100)
        || v == "Brother"
    {
        return Kind::Printer;
    }
    if matches!(v, "Synology" | "QNAP") || (port(5000) && port(5001)) {
        return Kind::Nas;
    }
    if has(
        &services,
        &[
            "googlecast",
            "airplay",
            "raop",
            "sonos",
            "spotify-connect",
            "amzn-wplay",
            "plexmediasvr",
        ],
    ) || matches!(v, "Sonos" | "Google" | "Amazon")
        || port(1400)
        || port(8009)
    {
        // A Mac or PC that also does AirPlay is still a computer.
        if !(port(22) || port(445) || has(&services, &["workstation", "ssh", "smb"])) {
            return Kind::Media;
        }
    }
    if has(&services, &["hap", "hue", "matter", "esphomelib", "shelly", "mqtt"])
        || matches!(v, "Espressif" | "Philips Hue")
    {
        return Kind::Iot;
    }
    if port(554) && !port(22) && !port(445) {
        return Kind::Camera;
    }
    if matches!(v, "Ubiquiti" | "AVM") {
        return Kind::AccessPoint;
    }
    if matches!(v, "MikroTik" | "Cisco" | "Netgear")
        && o.ports.iter().all(|p| [22, 53, 80, 443, 8080, 8443].contains(p))
    {
        return Kind::Switch;
    }
    if matches!(v, "QEMU/KVM" | "Proxmox" | "VMware" | "VirtualBox" | "Hyper-V") {
        return Kind::Virtual;
    }
    if port(8006) || port(NEXUS_PORT) || v == "Raspberry Pi" || has(&services, &["home-assistant", "octoprint"]) {
        return Kind::Server;
    }
    if port(62078) || (has(&services, &["companion-link"]) && !port(22) && !port(445)) {
        return Kind::Phone;
    }
    if port(3389) || port(445) || port(139) || o.netbios.is_some() || has(&services, &["workstation", "smb"]) {
        return Kind::Computer;
    }
    if port(22) {
        return Kind::Server;
    }
    if randomized && o.ports.is_empty() {
        return Kind::Phone;
    }
    Kind::Unknown
}

/// The part of a host name before the first dot, lowercased, for matching names across protocols.
fn short(s: &str) -> String {
    s.split('.').next().unwrap_or(s).to_lowercase()
}

pub fn best_name(o: &Observed) -> Option<String> {
    let clean = |s: &str| {
        let s = s.trim_end_matches('.').trim_end_matches(".local");
        // Fritz!Box and most home routers append their own domain.
        let s = s
            .strip_suffix(".fritz.box")
            .or_else(|| s.strip_suffix(".lan"))
            .or_else(|| s.strip_suffix(".home"))
            .or_else(|| s.strip_suffix(".localdomain"))
            .unwrap_or(s);
        s.to_string()
    };
    o.mdns
        .as_ref()
        .and_then(|m| m.instance.clone())
        .or_else(|| o.snmp.as_ref().and_then(|s| s.sys_name.clone()))
        .or_else(|| o.rdns.as_deref().map(clean))
        .or_else(|| o.netbios.clone())
        .or_else(|| o.mdns.as_ref().and_then(|m| m.hostname.as_deref().map(clean)))
        .filter(|s| !s.is_empty())
}

/// Works out who hangs off whom. Managed switches tell us through LLDP and their forwarding
/// tables; everything they don't know about is drawn under the gateway.
pub fn build_links(devices: &[Device], snmp: &HashMap<String, SnmpFacts>, gateway: Option<&str>) -> Vec<Link> {
    let by_mac: HashMap<&str, &Device> = devices
        .iter()
        .filter_map(|d| d.mac.as_deref().map(|m| (m, d)))
        .collect();
    let by_name: HashMap<String, &Device> = devices
        .iter()
        .flat_map(|d| {
            [d.name.as_deref(), d.hostname.as_deref()]
                .into_iter()
                .flatten()
                .map(move |n| (short(n), d))
        })
        .collect();
    let gateway_mac = gateway
        .and_then(|g| devices.iter().find(|d| d.id == g))
        .and_then(|d| d.mac.clone());

    // For each switch: the port facing the gateway, and how many MACs sit behind each port.
    let mut uplink: HashMap<&str, u32> = HashMap::new();
    let mut port_load: HashMap<(&str, u32), usize> = HashMap::new();
    for (id, f) in snmp {
        for (mac, port) in &f.fdb {
            *port_load.entry((id.as_str(), *port)).or_default() += 1;
            if Some(mac) == gateway_mac.as_ref() && Some(id.as_str()) != gateway {
                uplink.insert(id.as_str(), *port);
            }
        }
    }

    let mut parent: HashMap<String, Link> = HashMap::new();
    let mut ids: Vec<&String> = snmp.keys().collect();
    ids.sort();

    // 1. LLDP: the neighbour is the parent if it sits on our uplink port, otherwise our child.
    for id in &ids {
        let f = &snmp[*id];
        for n in &f.lldp {
            let other = n
                .chassis_mac
                .as_deref()
                .and_then(|m| by_mac.get(m).copied())
                .or_else(|| n.sys_name.as_deref().and_then(|s| by_name.get(&short(s)).copied()));
            let Some(other) = other else { continue };
            if &other.id == *id {
                continue;
            }
            let port = Some(format!("Port {}", n.local_port));
            let (from, to, port) =
                if uplink.get(id.as_str()) == Some(&n.local_port) || Some(other.id.as_str()) == gateway {
                    (other.id.clone(), (*id).clone(), None)
                } else {
                    ((*id).clone(), other.id.clone(), port)
                };
            if Some(to.as_str()) == gateway {
                continue;
            }
            parent.entry(to.clone()).or_insert(Link {
                from,
                to,
                via: Via::Lldp,
                port,
            });
        }
    }

    // 2. Forwarding tables: pick the switch port with the fewest MACs behind it, i.e. the closest one.
    for d in devices {
        if parent.contains_key(&d.id) || Some(d.id.as_str()) == gateway {
            continue;
        }
        let Some(mac) = &d.mac else { continue };
        let mut best: Option<(&str, u32, usize)> = None;
        for id in &ids {
            if **id == d.id {
                continue;
            }
            for (m, port) in &snmp[*id].fdb {
                if m != mac || uplink.get(id.as_str()) == Some(port) {
                    continue;
                }
                let load = port_load[&(id.as_str(), *port)];
                if best.is_none_or(|(_, _, l)| load < l) {
                    best = Some((id.as_str(), *port, load));
                }
            }
        }
        if let Some((sw, port, _)) = best {
            parent.insert(
                d.id.clone(),
                Link {
                    from: sw.to_string(),
                    to: d.id.clone(),
                    via: Via::Fdb,
                    port: Some(format!("Port {port}")),
                },
            );
        }
    }

    // 3. Everyone else: under the gateway.
    if let Some(g) = gateway {
        for d in devices {
            if d.id != g && !parent.contains_key(&d.id) {
                parent.insert(
                    d.id.clone(),
                    Link {
                        from: g.to_string(),
                        to: d.id.clone(),
                        via: Via::Assumed,
                        port: None,
                    },
                );
            }
        }
    }

    // Break any cycle LLDP data could create by dropping links whose child is an ancestor of the parent.
    let mut links: Vec<Link> = parent.into_values().collect();
    links.sort_by(|a, b| a.to.cmp(&b.to));
    let up: HashMap<String, String> = links.iter().map(|l| (l.to.clone(), l.from.clone())).collect();
    links.retain(|l| {
        let mut seen = HashSet::new();
        let mut cur = l.from.clone();
        while let Some(p) = up.get(&cur) {
            if *p == l.to || !seen.insert(cur.clone()) {
                return false;
            }
            cur = p.clone();
        }
        true
    });
    links
}

pub fn device_id(ip: Ipv4Addr, mac: Option<&str>) -> String {
    mac.map(str::to_string).unwrap_or_else(|| ip.to_string())
}

pub fn vendor_of(mac: Option<&str>) -> Option<String> {
    mac.and_then(oui::vendor).map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dev(id: &str, ip: u8, gw: bool) -> Device {
        Device {
            id: id.into(),
            ip: Ipv4Addr::new(192, 168, 1, ip),
            mac: Some(id.into()),
            vendor: None,
            randomized_mac: false,
            name: None,
            hostname: None,
            kind: Kind::Unknown,
            model: None,
            description: None,
            services: vec![],
            ports: vec![],
            rtt_ms: None,
            is_self: false,
            is_gateway: gw,
            nexus: false,
            snmp: false,
            online: true,
            first_seen: 0,
            last_seen: 0,
        }
    }

    fn parent_of<'a>(links: &'a [Link], id: &str) -> Option<&'a Link> {
        links.iter().find(|l| l.to == id)
    }

    #[test]
    fn places_devices_behind_the_closest_switch() {
        // gw -- sw1(port 1 uplink) -- port 5 -- sw2(port 1 uplink) -- port 3 -- pc
        //                          -- port 2 -- tv
        let devices = vec![
            dev("gw", 1, true),
            dev("sw1", 2, false),
            dev("sw2", 3, false),
            dev("pc", 10, false),
            dev("tv", 11, false),
            dev("phone", 12, false),
        ];
        let mut snmp = HashMap::new();
        snmp.insert(
            "sw1".to_string(),
            SnmpFacts {
                fdb: vec![("gw".into(), 1), ("sw2".into(), 5), ("pc".into(), 5), ("tv".into(), 2)],
                ..Default::default()
            },
        );
        snmp.insert(
            "sw2".to_string(),
            SnmpFacts {
                fdb: vec![("gw".into(), 1), ("sw1".into(), 1), ("pc".into(), 3)],
                ..Default::default()
            },
        );
        let links = build_links(&devices, &snmp, Some("gw"));
        assert_eq!(parent_of(&links, "pc").unwrap().from, "sw2");
        assert_eq!(parent_of(&links, "pc").unwrap().port.as_deref(), Some("Port 3"));
        assert_eq!(parent_of(&links, "sw2").unwrap().from, "sw1");
        assert_eq!(parent_of(&links, "tv").unwrap().from, "sw1");
        assert_eq!(parent_of(&links, "sw1").unwrap().from, "gw");
        assert_eq!(parent_of(&links, "sw1").unwrap().via, Via::Assumed);
        assert_eq!(parent_of(&links, "phone").unwrap().via, Via::Assumed);
        assert!(parent_of(&links, "gw").is_none());
    }

    #[test]
    fn lldp_neighbours_by_name() {
        let mut devices = vec![dev("gw", 1, true), dev("sw1", 2, false), dev("ap", 3, false)];
        devices[2].mac = None;
        devices[2].id = "192.168.1.3".into();
        devices[2].hostname = Some("ap-hallway.lan".into());
        let mut snmp = HashMap::new();
        snmp.insert(
            "sw1".to_string(),
            SnmpFacts {
                fdb: vec![("gw".into(), 1)],
                lldp: vec![
                    LldpNeighbor {
                        local_port: 8,
                        chassis_mac: None,
                        sys_name: Some("AP-Hallway".into()),
                    },
                    LldpNeighbor {
                        local_port: 1,
                        chassis_mac: Some("gw".into()),
                        sys_name: None,
                    },
                ],
                ..Default::default()
            },
        );
        let links = build_links(&devices, &snmp, Some("gw"));
        let l = parent_of(&links, "192.168.1.3").unwrap();
        assert_eq!(
            (l.from.as_str(), l.via, l.port.as_deref()),
            ("sw1", Via::Lldp, Some("Port 8"))
        );
        assert_eq!(parent_of(&links, "sw1").unwrap().from, "gw");
    }

    #[test]
    fn classifies_common_devices() {
        let o = |ports: &[u16], services: &[&str]| Observed {
            ports: ports.to_vec(),
            mdns: Some(MdnsHost {
                services: services.iter().map(|s| s.to_string()).collect(),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert_eq!(classify(&o(&[], &["googlecast"]), None, false, false), Kind::Media);
        assert_eq!(
            classify(&o(&[22, 445], &["airplay"]), None, false, false),
            Kind::Computer
        );
        assert_eq!(classify(&o(&[631, 80], &["ipp"]), None, false, false), Kind::Printer);
        assert_eq!(classify(&o(&[5000, 5001, 445], &[]), None, false, false), Kind::Nas);
        assert_eq!(classify(&o(&[22, 8790], &[]), None, false, false), Kind::Server);
        assert_eq!(classify(&o(&[], &[]), None, false, true), Kind::Phone);
        assert_eq!(classify(&o(&[80], &[]), Some("Espressif"), false, false), Kind::Iot);
        assert_eq!(classify(&o(&[], &[]), None, true, false), Kind::Router);
        let sw = Observed {
            snmp: Some(SnmpFacts {
                bridge_ports: Some(24),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert_eq!(classify(&sw, None, false, false), Kind::Switch);
    }
}
