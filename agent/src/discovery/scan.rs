//! One discovery pass: find live hosts, then ask each what it is.
//!
//! 1. Sweep: a UDP nudge to every address makes the kernel ARP for it, and TCP probes on a few
//!    common ports catch hosts that ignore ARP-only traffic. No root or raw sockets needed.
//! 2. Read the neighbour (ARP) table for MAC addresses.
//! 3. In parallel, for live hosts only: more TCP ports, mDNS, reverse DNS, NetBIOS and SNMP
//!    (switch forwarding tables and LLDP neighbours).

use std::{
    collections::{BTreeSet, HashMap},
    net::{IpAddr, Ipv4Addr, SocketAddr},
    time::Duration,
};

use futures_util::{StreamExt, stream};
use serde::Serialize;
use tokio::{net::UdpSocket, time::Instant};

use super::{
    dns,
    model::{LldpNeighbor, NEXUS_PORT, Observed, SnmpFacts},
    oui, snmp,
};

/// Probed on every address. Chosen so that almost any live device answers at least one,
/// even if only with a reset: web UIs, SSH, Windows file sharing, iPhones (62078).
const SWEEP_PORTS: &[u16] = &[80, 443, 22, 445, 62078];
/// Probed on live hosts only, to tell what they are.
const DETAIL_PORTS: &[u16] = &[
    53, 139, 548, 554, 631, 1400, 1883, 3389, 5000, 5001, 5900, 8006, 8008, 8009, 8080, 8096, 8123, 8443, 9100, 32400,
    NEXUS_PORT,
];
const SWEEP_TIMEOUT: Duration = Duration::from_millis(400);
const DETAIL_TIMEOUT: Duration = Duration::from_millis(600);
/// Concurrent TCP connects. Stays well under the usual 1024 open-files limit.
const CONCURRENCY: usize = 384;
/// Largest range scanned per interface; wider networks are scanned as the /24 around us.
const MAX_HOSTS: u32 = 1024;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Subnet {
    pub interface: String,
    pub cidr: String,
    #[serde(skip)]
    pub addr: Ipv4Addr,
    #[serde(skip)]
    pub prefix: u8,
    #[serde(skip)]
    pub mac: Option<String>,
}

impl Subnet {
    pub fn new(interface: &str, addr: Ipv4Addr, prefix: u8, mac: Option<String>) -> Self {
        let net = Ipv4Addr::from(u32::from(addr) & mask(prefix));
        Self {
            interface: interface.into(),
            cidr: format!("{net}/{prefix}"),
            addr,
            prefix,
            mac,
        }
    }

    pub fn contains(&self, ip: Ipv4Addr) -> bool {
        u32::from(ip) & mask(self.prefix) == u32::from(self.addr) & mask(self.prefix)
    }

    /// Every host address to probe, without the network, broadcast and our own address.
    pub fn hosts(&self) -> Vec<Ipv4Addr> {
        let mut prefix = self.prefix;
        if (1u64 << (32 - prefix as u32)) > MAX_HOSTS as u64 {
            prefix = 24;
        }
        if prefix >= 31 {
            return vec![];
        }
        let base = u32::from(self.addr) & mask(prefix);
        let size = 1u32 << (32 - prefix as u32);
        (base + 1..base + size - 1)
            .map(Ipv4Addr::from)
            .filter(|ip| *ip != self.addr)
            .collect()
    }
}

fn mask(prefix: u8) -> u32 {
    if prefix == 0 {
        0
    } else {
        u32::MAX << (32 - prefix as u32)
    }
}

/// Parses "192.168.1.0/24".
pub fn parse_cidr(s: &str) -> Option<(Ipv4Addr, u8)> {
    let (a, p) = s.trim().split_once('/')?;
    let prefix: u8 = p.parse().ok()?;
    (prefix <= 32).then_some(())?;
    Some((a.parse().ok()?, prefix))
}

fn skip_interface(name: &str) -> bool {
    let n = name.to_lowercase();
    [
        "lo",
        "docker",
        "br-",
        "veth",
        "virbr",
        "cni",
        "flannel",
        "cali",
        "tailscale",
        "zt",
        "wg",
        "tun",
        "utun",
        "vethernet",
    ]
    .iter()
    .any(|p| n.starts_with(p))
}

/// Every IPv4 address of this machine with its interface, without Docker's own networks.
pub fn interface_ips() -> Vec<(String, Ipv4Addr)> {
    let Ok(nets) = sysinfo::Networks::new_with_refreshed_list() else {
        return vec![];
    };
    let mut out = Vec::new();
    for (name, data) in nets.iter() {
        let name = name.to_string_lossy().into_owned();
        if skip_interface(&name) && !name.starts_with("tailscale") {
            continue;
        }
        for n in data.ip_networks() {
            if let IpAddr::V4(v4) = n.addr {
                out.push((name.clone(), v4));
            }
        }
    }
    out
}

fn is_lan(ip: Ipv4Addr) -> bool {
    ip.is_private() && !ip.is_loopback() && !ip.is_link_local()
}

/// The LANs this machine sits on: private IPv4 networks on physical-looking interfaces.
pub fn local_subnets() -> Vec<Subnet> {
    let Ok(nets) = sysinfo::Networks::new_with_refreshed_list() else {
        return vec![];
    };
    let mut out = Vec::new();
    for (name, data) in nets.iter() {
        let name = name.to_string_lossy();
        if skip_interface(&name) {
            continue;
        }
        let mac = oui::normalize_mac(&data.mac_address().to_string());
        for n in data.ip_networks() {
            if let IpAddr::V4(v4) = n.addr
                && is_lan(v4)
                && n.prefix >= 8
            {
                let s = Subnet::new(&name, v4, n.prefix, mac.clone());
                if !out.iter().any(|o: &Subnet| o.cidr == s.cidr) {
                    out.push(s);
                }
            }
        }
    }
    out
}

/// The default gateway, from the kernel routing table (Linux).
pub fn default_gateway() -> Option<Ipv4Addr> {
    let s = std::fs::read_to_string("/proc/net/route").ok()?;
    parse_proc_route(&s)
}

pub fn parse_proc_route(s: &str) -> Option<Ipv4Addr> {
    s.lines().skip(1).find_map(|l| {
        let f: Vec<&str> = l.split_whitespace().collect();
        if f.len() > 2 && f[1] == "00000000" {
            let g = u32::from_str_radix(f[2], 16).ok()?;
            (g != 0).then(|| Ipv4Addr::from(g.swap_bytes()))
        } else {
            None
        }
    })
}

/// IP -> MAC from the neighbour table.
pub async fn neighbour_table() -> HashMap<Ipv4Addr, String> {
    if let Ok(s) = tokio::fs::read_to_string("/proc/net/arp").await {
        return parse_proc_arp(&s);
    }
    // macOS, BSD and Windows: `arp -a` prints one neighbour per line in slightly different shapes.
    match tokio::process::Command::new("arp").arg("-a").output().await {
        Ok(o) => parse_arp_a(&String::from_utf8_lossy(&o.stdout)),
        Err(_) => HashMap::new(),
    }
}

pub fn parse_proc_arp(s: &str) -> HashMap<Ipv4Addr, String> {
    s.lines()
        .skip(1)
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            let flags = u32::from_str_radix(f.get(2)?.trim_start_matches("0x"), 16).ok()?;
            if flags & 0x2 == 0 {
                return None;
            }
            Some((f[0].parse().ok()?, oui::normalize_mac(f.get(3)?)?))
        })
        .collect()
}

pub fn parse_arp_a(s: &str) -> HashMap<Ipv4Addr, String> {
    s.lines()
        .filter_map(|l| {
            let mut ip = None;
            let mut mac = None;
            for tok in l.split_whitespace() {
                let t = tok.trim_matches(|c| c == '(' || c == ')');
                if ip.is_none() {
                    ip = t.parse::<Ipv4Addr>().ok();
                }
                if mac.is_none() && (t.contains(':') || t.contains('-')) {
                    // macOS drops leading zeros ("0:1a:2b:..."); pad each part.
                    let parts: Vec<String> = t.split([':', '-']).map(|p| format!("{p:0>2}")).collect();
                    if parts.len() == 6 {
                        mac = oui::normalize_mac(&parts.join(":"));
                    }
                }
            }
            Some((ip?, mac?))
        })
        .collect()
}

#[derive(Debug, Clone, Copy)]
enum Probe {
    Open(f32),
    Closed(f32),
    Silent,
}

async fn tcp_probe(ip: Ipv4Addr, port: u16, timeout: Duration) -> Probe {
    let start = Instant::now();
    let ms = || start.elapsed().as_secs_f32() * 1000.0;
    match tokio::time::timeout(
        timeout,
        tokio::net::TcpStream::connect(SocketAddr::new(IpAddr::V4(ip), port)),
    )
    .await
    {
        Ok(Ok(_)) => Probe::Open(ms()),
        Ok(Err(e)) if e.kind() == std::io::ErrorKind::ConnectionRefused => Probe::Closed(ms()),
        _ => Probe::Silent,
    }
}

#[derive(Default)]
struct PortResults {
    open: BTreeSet<u16>,
    rtt: Option<f32>,
    alive: bool,
}

async fn probe_ports(targets: Vec<(Ipv4Addr, u16)>, timeout: Duration) -> HashMap<Ipv4Addr, PortResults> {
    let mut out: HashMap<Ipv4Addr, PortResults> = HashMap::new();
    let mut s = stream::iter(targets)
        .map(|(ip, port)| async move { (ip, port, tcp_probe(ip, port, timeout).await) })
        .buffer_unordered(CONCURRENCY);
    while let Some((ip, port, r)) = s.next().await {
        let e = out.entry(ip).or_default();
        let t = match r {
            Probe::Open(t) => {
                e.open.insert(port);
                t
            }
            Probe::Closed(t) => t,
            Probe::Silent => continue,
        };
        e.alive = true;
        e.rtt = Some(e.rtt.map_or(t, |r: f32| r.min(t)));
    }
    out
}

/// Sends one tiny UDP datagram to every host so the kernel resolves (ARPs) each address.
async fn arp_nudge(hosts: &[Ipv4Addr]) {
    let Ok(sock) = UdpSocket::bind("0.0.0.0:0").await else {
        return;
    };
    for ip in hosts {
        let _ = sock.send_to(&[0], SocketAddr::new(IpAddr::V4(*ip), 9)).await;
    }
}

async fn snmp_facts(ip: Ipv4Addr, communities: &[String]) -> Option<SnmpFacts> {
    for community in communities {
        let Ok(mut c) = snmp::Client::connect(ip, community, Duration::from_millis(700)).await else {
            continue;
        };
        let Some(v) = c
            .get(&[
                snmp::SYS_DESCR,
                snmp::SYS_NAME,
                snmp::IP_FORWARDING,
                snmp::DOT1D_BASE_NUM_PORTS,
            ])
            .await
        else {
            continue;
        };
        let mut f = SnmpFacts {
            sys_descr: v.first().and_then(snmp::Value::text),
            sys_name: v.get(1).and_then(snmp::Value::text),
            forwarding: v.get(2).and_then(snmp::Value::int) == Some(1),
            bridge_ports: v.get(3).and_then(snmp::Value::int),
            ..Default::default()
        };
        let looks_like_bridge = f.bridge_ports.is_some_and(|n| n > 0)
            || f.sys_descr
                .as_deref()
                .is_some_and(|d| d.to_lowercase().contains("switch"));
        if looks_like_bridge {
            let mut rows = c.walk(snmp::DOT1Q_TP_FDB_PORT, 8192).await;
            if rows.is_empty() {
                rows = c.walk(snmp::DOT1D_TP_FDB_PORT, 8192).await;
            }
            for (idx, val) in rows {
                if idx.len() < 6 {
                    continue;
                }
                let mac: Vec<u8> = idx[idx.len() - 6..].iter().map(|&x| x as u8).collect();
                if let (Some(mac), Some(port)) = (oui::mac_from_bytes(&mac), val.int())
                    && port > 0
                    && !f.fdb.iter().any(|(m, p)| *m == mac && *p == port as u32)
                {
                    f.fdb.push((mac, port as u32));
                }
            }
        }
        // LLDP is cheap to ask for and also helps with routers and access points.
        let names = c.walk(snmp::LLDP_REM_SYS_NAME, 512).await;
        let chassis = c.walk(snmp::LLDP_REM_CHASSIS_ID, 512).await;
        let mut lldp: HashMap<(u32, u32), LldpNeighbor> = HashMap::new();
        for (idx, val) in chassis {
            if idx.len() >= 3 {
                let mac = match &val {
                    snmp::Value::Bytes(b) if b.len() == 6 => oui::mac_from_bytes(b),
                    other => other.text().and_then(|t| oui::normalize_mac(&t)),
                };
                let e = lldp.entry((idx[1], idx[2])).or_default();
                e.local_port = idx[1];
                e.chassis_mac = mac;
            }
        }
        for (idx, val) in names {
            if idx.len() >= 3 {
                let e = lldp.entry((idx[1], idx[2])).or_default();
                e.local_port = idx[1];
                e.sys_name = val.text();
            }
        }
        let mut lldp: Vec<_> = lldp.into_values().collect();
        lldp.sort_by_key(|n| n.local_port);
        f.lldp = lldp;
        return Some(f);
    }
    None
}

pub struct ScanResult {
    pub subnets: Vec<Subnet>,
    pub gateway: Option<Ipv4Addr>,
    pub hosts: HashMap<Ipv4Addr, Observed>,
}

pub async fn run(subnets: Vec<Subnet>, communities: &[String]) -> ScanResult {
    let t0 = Instant::now();
    let mut targets: Vec<Ipv4Addr> = subnets.iter().flat_map(Subnet::hosts).collect();
    targets.sort();
    targets.dedup();
    let own: Vec<Ipv4Addr> = subnets.iter().map(|s| s.addr).collect();

    // 1. Sweep.
    arp_nudge(&targets).await;
    let sweep = probe_ports(
        targets
            .iter()
            .flat_map(|ip| SWEEP_PORTS.iter().map(move |p| (*ip, *p)))
            .collect(),
        SWEEP_TIMEOUT,
    );
    // mDNS answers trickle in for a moment; listen while the sweep runs.
    let mdns = dns::mdns_browse(Duration::from_millis(2500));
    let (mut ports, mdns) = tokio::join!(sweep, mdns);

    // Give slow ARP replies (sleeping phones, IoT) a moment before reading the table.
    tokio::time::sleep(Duration::from_millis(1500).saturating_sub(t0.elapsed())).await;
    let arp = neighbour_table().await;

    let in_scope = |ip: &Ipv4Addr| subnets.iter().any(|s| s.contains(*ip)) && !own.contains(ip);
    let mut alive: BTreeSet<Ipv4Addr> = arp.keys().copied().filter(in_scope).collect();
    alive.extend(ports.iter().filter(|(_, r)| r.alive).map(|(ip, _)| *ip));
    alive.extend(mdns.keys().copied().filter(in_scope));
    let alive: Vec<Ipv4Addr> = alive.into_iter().collect();
    tracing::debug!("discovery: {} of {} addresses answered", alive.len(), targets.len());

    // 2. Details for live hosts.
    let detail = probe_ports(
        alive
            .iter()
            .flat_map(|ip| DETAIL_PORTS.iter().map(move |p| (*ip, *p)))
            .collect(),
        DETAIL_TIMEOUT,
    );
    let gateway = default_gateway();
    let mut servers = dns::system_nameservers();
    if let Some(g) = gateway
        && !servers.contains(&g)
    {
        servers.push(g);
    }
    let rdns = dns::reverse_lookup(&alive, &servers, Duration::from_millis(1200));
    let netbios = dns::netbios_names(&alive, Duration::from_millis(1200));
    let snmp = stream::iter(alive.clone())
        .map(|ip| async move { (ip, snmp_facts(ip, communities).await) })
        .buffer_unordered(64)
        .collect::<Vec<_>>();
    let (detail, rdns, netbios, snmp) = tokio::join!(detail, rdns, netbios, snmp);

    for (ip, r) in detail {
        let e = ports.entry(ip).or_default();
        e.open.extend(r.open);
        e.rtt = match (e.rtt, r.rtt) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
    }
    let mut snmp: HashMap<Ipv4Addr, SnmpFacts> = snmp.into_iter().filter_map(|(ip, f)| Some((ip, f?))).collect();

    let mut hosts = HashMap::new();
    for ip in alive {
        let p = ports.remove(&ip).unwrap_or_default();
        hosts.insert(
            ip,
            Observed {
                ip: Some(ip),
                mac: arp.get(&ip).cloned(),
                rtt_ms: p.rtt,
                ports: p.open.into_iter().collect(),
                mdns: mdns.get(&ip).cloned(),
                rdns: rdns.get(&ip).cloned(),
                netbios: netbios.get(&ip).cloned(),
                snmp: snmp.remove(&ip),
            },
        );
    }

    // Without a routing table (not Linux), the router is the .1 or .254 that serves DNS.
    let gateway = gateway.or_else(|| {
        hosts
            .iter()
            .filter(|(ip, h)| matches!(ip.octets()[3], 1 | 254) && h.ports.contains(&53))
            .map(|(ip, _)| *ip)
            .min()
    });

    ScanResult {
        subnets,
        gateway,
        hosts,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subnet_hosts() {
        let s = Subnet::new("eth0", Ipv4Addr::new(192, 168, 1, 20), 24, None);
        assert_eq!(s.cidr, "192.168.1.0/24");
        let h = s.hosts();
        assert_eq!(h.len(), 253);
        assert!(!h.contains(&Ipv4Addr::new(192, 168, 1, 20)));
        assert_eq!(h[0], Ipv4Addr::new(192, 168, 1, 1));
        // A /16 is too big to sweep; we fall back to our own /24.
        let big = Subnet::new("eth0", Ipv4Addr::new(10, 0, 5, 9), 16, None);
        assert_eq!(big.hosts().len(), 253);
        assert!(big.hosts().contains(&Ipv4Addr::new(10, 0, 5, 1)));
        assert_eq!(
            Subnet::new("x", Ipv4Addr::new(10, 0, 0, 1), 22, None).hosts().len(),
            1021
        );
        assert_eq!(parse_cidr("10.1.2.0/23"), Some((Ipv4Addr::new(10, 1, 2, 0), 23)));
        assert_eq!(parse_cidr("10.1.2.0/33"), None);
    }

    #[test]
    fn reads_kernel_tables() {
        let route =
            "Iface\tDestination\tGateway \tFlags\nwlan0\t0001A8C0\t00000000\t0001\neth0\t00000000\t0101A8C0\t0003\n";
        assert_eq!(parse_proc_route(route), Some(Ipv4Addr::new(192, 168, 1, 1)));
        let arp = "IP address       HW type     Flags       HW address            Mask     Device\n\
                   192.168.1.1      0x1         0x2         3c:a6:2f:00:11:22     *        eth0\n\
                   192.168.1.77     0x1         0x0         00:00:00:00:00:00     *        eth0\n";
        let t = parse_proc_arp(arp);
        assert_eq!(t.len(), 1);
        assert_eq!(t[&Ipv4Addr::new(192, 168, 1, 1)], "3c:a6:2f:00:11:22");
    }

    #[test]
    fn reads_arp_a_on_windows_and_macos() {
        let win = "Interface: 192.168.1.10 --- 0x5\n  Internet Address      Physical Address      Type\n  192.168.1.1           3c-a6-2f-00-11-22     dynamic\n  192.168.1.255         ff-ff-ff-ff-ff-ff     static\n";
        let t = parse_arp_a(win);
        assert_eq!(t.len(), 1);
        assert_eq!(t[&Ipv4Addr::new(192, 168, 1, 1)], "3c:a6:2f:00:11:22");
        let mac =
            "? (192.168.1.5) at 0:11:32:a:b:c on en0 ifscope [ethernet]\n? (192.168.1.6) at (incomplete) on en0\n";
        let t = parse_arp_a(mac);
        assert_eq!(t[&Ipv4Addr::new(192, 168, 1, 5)], "00:11:32:0a:0b:0c");
        assert_eq!(t.len(), 1);
    }
}
