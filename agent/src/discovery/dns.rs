//! Just enough DNS to name devices: mDNS service browsing, reverse (PTR) lookups and NetBIOS
//! status queries. Hand-rolled so discovery needs no extra daemons or crates.

use std::{
    collections::HashMap,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    time::Duration,
};

use tokio::{net::UdpSocket, time::Instant};

pub const TYPE_A: u16 = 1;
const TYPE_PTR: u16 = 12;
const TYPE_TXT: u16 = 16;
const TYPE_SRV: u16 = 33;
pub const TYPE_AAAA: u16 = 28;
const TYPE_NSEC: u16 = 47;
pub const TYPE_ANY: u16 = 255;

/// mDNS service types worth asking for on a home or office LAN. Each answer says what a device does.
pub const MDNS_SERVICES: &[&str] = &[
    "_http._tcp",
    "_https._tcp",
    "_ssh._tcp",
    "_sftp-ssh._tcp",
    "_smb._tcp",
    "_afpovertls._tcp",
    "_nfs._tcp",
    "_device-info._tcp",
    "_workstation._tcp",
    "_companion-link._tcp",
    "_googlecast._tcp",
    "_airplay._tcp",
    "_raop._tcp",
    "_spotify-connect._tcp",
    "_sonos._tcp",
    "_amzn-wplay._tcp",
    "_ipp._tcp",
    "_ipps._tcp",
    "_printer._tcp",
    "_pdl-datastream._tcp",
    "_scanner._tcp",
    "_uscan._tcp",
    "_hap._tcp",
    "_hue._tcp",
    "_matter._tcp",
    "_home-assistant._tcp",
    "_esphomelib._tcp",
    "_shelly._tcp",
    "_mqtt._tcp",
    "_plexmediasvr._tcp",
    "_octoprint._tcp",
];

#[derive(Debug, Clone, Default)]
pub struct MdnsHost {
    pub hostname: Option<String>,
    /// Service types without the leading underscore and protocol, e.g. `googlecast`.
    pub services: Vec<String>,
    /// A friendly instance name, e.g. "Living Room TV".
    pub instance: Option<String>,
    /// Model from a `_device-info` TXT record or similar.
    pub model: Option<String>,
}

// ---------------------------------------------------------------------------------------------
// Wire format

fn put_name(out: &mut Vec<u8>, name: &str) {
    for label in name.trim_end_matches('.').split('.') {
        let l = &label.as_bytes()[..label.len().min(63)];
        out.push(l.len() as u8);
        out.extend_from_slice(l);
    }
    out.push(0);
}

/// The questions of a DNS query (name and type). `None` for responses and broken packets.
pub fn questions(buf: &[u8]) -> Option<Vec<(String, u16)>> {
    if buf.len() < 12 || buf[2] & 0x80 != 0 {
        return None;
    }
    let count = u16::from_be_bytes([buf[4], buf[5]]);
    let mut pos = 12;
    let mut out = Vec::new();
    for _ in 0..count {
        let (name, p) = read_name(buf, pos)?;
        let q = buf.get(p..p + 4)?;
        out.push((name, u16::from_be_bytes([q[0], q[1]])));
        pos = p + 4;
    }
    Some(out)
}

/// An mDNS answer "`name` is at `ip`, and has no other address". The second part (NSEC) keeps
/// clients that also ask for IPv6 from waiting. `legacy` is the query ID and type of a plain
/// DNS client that wants them repeated (RFC 6762 6.7).
pub fn address_answer(name: &str, ip: Ipv4Addr, asked: u16, legacy: Option<u16>) -> Vec<u8> {
    let mut out = Vec::with_capacity(128);
    out.extend_from_slice(&legacy.unwrap_or(0).to_be_bytes());
    out.extend_from_slice(&0x8400u16.to_be_bytes());
    for n in [u16::from(legacy.is_some()), 1, 0, 1] {
        out.extend_from_slice(&n.to_be_bytes());
    }
    if legacy.is_some() {
        put_name(&mut out, name);
        out.extend_from_slice(&asked.to_be_bytes());
        out.extend_from_slice(&1u16.to_be_bytes());
    }
    // Multicast answers carry the "this replaces what you cached" bit.
    let (class, ttl) = if legacy.is_some() { (1u16, 10u32) } else { (0x8001, 120) };
    let mut record = |ty: u16, data: &[u8]| {
        put_name(&mut out, name);
        out.extend_from_slice(&ty.to_be_bytes());
        out.extend_from_slice(&class.to_be_bytes());
        out.extend_from_slice(&ttl.to_be_bytes());
        out.extend_from_slice(&(data.len() as u16).to_be_bytes());
        out.extend_from_slice(data);
    };
    let mut nsec = Vec::new();
    put_name(&mut nsec, name);
    // Window 0, one byte of types: only bit 1 (A) is set.
    nsec.extend_from_slice(&[0, 1, 0x40]);
    if asked == TYPE_AAAA {
        record(TYPE_NSEC, &nsec);
        record(TYPE_A, &ip.octets());
    } else {
        record(TYPE_A, &ip.octets());
        record(TYPE_NSEC, &nsec);
    }
    out
}

/// Who answers to `name` (ending in `.local`) on the LAN right now.
pub async fn mdns_resolve(name: &str, wait: Duration) -> Vec<Ipv4Addr> {
    let Ok(sock) = UdpSocket::bind("0.0.0.0:0").await else {
        return vec![];
    };
    let _ = sock.send_to(&query(0, 0, &[(name, TYPE_A)]), "224.0.0.251:5353").await;
    let mut found = vec![];
    let mut buf = vec![0u8; 1500];
    let deadline = Instant::now() + wait;
    while let Ok(Ok((n, _))) = tokio::time::timeout_at(deadline, sock.recv_from(&mut buf)).await {
        for r in parse(&buf[..n]).map(|(_, r)| r).unwrap_or_default() {
            if let RData::A(ip) = r.data
                && r.name.eq_ignore_ascii_case(name)
            {
                found.push(ip);
            }
        }
    }
    found
}

fn query(id: u16, flags: u16, questions: &[(&str, u16)]) -> Vec<u8> {
    let mut out = Vec::with_capacity(512);
    out.extend_from_slice(&id.to_be_bytes());
    out.extend_from_slice(&flags.to_be_bytes());
    out.extend_from_slice(&(questions.len() as u16).to_be_bytes());
    out.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
    for (name, ty) in questions {
        put_name(&mut out, name);
        out.extend_from_slice(&ty.to_be_bytes());
        out.extend_from_slice(&1u16.to_be_bytes());
    }
    out
}

/// Reads a possibly compressed name at `pos`. Returns the name and the position after it.
fn read_name(buf: &[u8], mut pos: usize) -> Option<(String, usize)> {
    let mut labels: Vec<String> = Vec::new();
    let mut end = None;
    for _ in 0..64 {
        let len = *buf.get(pos)? as usize;
        if len == 0 {
            return Some((labels.join("."), end.unwrap_or(pos + 1)));
        }
        if len & 0xC0 == 0xC0 {
            let ptr = ((len & 0x3F) << 8) | *buf.get(pos + 1)? as usize;
            end.get_or_insert(pos + 2);
            pos = ptr;
            continue;
        }
        let label = buf.get(pos + 1..pos + 1 + len)?;
        labels.push(String::from_utf8_lossy(label).into_owned());
        pos += 1 + len;
    }
    None
}

#[derive(Debug)]
pub struct Record {
    pub name: String,
    pub data: RData,
}

#[derive(Debug)]
pub enum RData {
    A(Ipv4Addr),
    Ptr(String),
    Srv { target: String },
    Txt(Vec<String>),
    Other,
}

/// Parses every answer, authority and additional record of a DNS message.
pub fn parse(buf: &[u8]) -> Option<(u16, Vec<Record>)> {
    if buf.len() < 12 {
        return None;
    }
    let id = u16::from_be_bytes([buf[0], buf[1]]);
    let qd = u16::from_be_bytes([buf[4], buf[5]]) as usize;
    let rr = [6, 8, 10]
        .iter()
        .map(|&i| u16::from_be_bytes([buf[i], buf[i + 1]]) as usize)
        .sum::<usize>();
    let mut pos = 12;
    for _ in 0..qd {
        let (_, p) = read_name(buf, pos)?;
        pos = p + 4;
    }
    let mut out = Vec::new();
    for _ in 0..rr {
        let (name, p) = read_name(buf, pos)?;
        let h = buf.get(p..p + 10)?;
        let ty = u16::from_be_bytes([h[0], h[1]]);
        let len = u16::from_be_bytes([h[8], h[9]]) as usize;
        let start = p + 10;
        let rdata = buf.get(start..start + len)?;
        let data = match ty {
            TYPE_A if len == 4 => RData::A(Ipv4Addr::new(rdata[0], rdata[1], rdata[2], rdata[3])),
            TYPE_PTR => RData::Ptr(read_name(buf, start)?.0),
            TYPE_SRV if len > 6 => RData::Srv {
                target: read_name(buf, start + 6)?.0,
            },
            TYPE_TXT => {
                let mut v = Vec::new();
                let mut i = 0;
                while i < rdata.len() {
                    let l = rdata[i] as usize;
                    if let Some(s) = rdata.get(i + 1..i + 1 + l) {
                        v.push(String::from_utf8_lossy(s).into_owned());
                    }
                    i += 1 + l;
                }
                RData::Txt(v)
            }
            _ => RData::Other,
        };
        out.push(Record { name, data });
        pos = start + len;
    }
    Some((id, out))
}

// ---------------------------------------------------------------------------------------------
// mDNS

/// Asks the LAN for the service types above and listens for `wait`. Result is keyed by IPv4.
pub async fn mdns_browse(wait: Duration) -> HashMap<Ipv4Addr, MdnsHost> {
    let names: Vec<String> = MDNS_SERVICES.iter().map(|s| format!("{s}.local")).collect();
    let questions: Vec<(&str, u16)> = names.iter().map(|n| (n.as_str(), TYPE_PTR)).collect();
    // An ephemeral source port makes responders answer by unicast ("legacy unicast", RFC 6762 6.7),
    // so this works next to avahi or mDNSResponder without fighting over port 5353.
    let sock = match UdpSocket::bind("0.0.0.0:0").await {
        Ok(s) => s,
        Err(e) => {
            tracing::debug!("mdns: bind failed: {e}");
            return HashMap::new();
        }
    };
    let group: SocketAddr = "224.0.0.251:5353".parse().unwrap();
    // Several smaller packets: some responders drop queries with many questions.
    for chunk in questions.chunks(8) {
        let _ = sock.send_to(&query(0, 0, chunk), group).await;
    }

    let mut records = Vec::new();
    let mut buf = vec![0u8; 9000];
    let deadline = Instant::now() + wait;
    let mut resent = false;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        // Ask once more halfway through: mDNS is lossy on busy Wi-Fi.
        if !resent && left < wait / 2 {
            resent = true;
            for chunk in questions.chunks(8) {
                let _ = sock.send_to(&query(0, 0, chunk), group).await;
            }
        }
        match tokio::time::timeout(left.min(wait / 2), sock.recv_from(&mut buf)).await {
            Ok(Ok((n, from))) => {
                if let Some((_, rs)) = parse(&buf[..n]) {
                    records.push((from.ip(), rs));
                }
            }
            Ok(Err(_)) => break,
            Err(_) => {}
        }
    }
    mdns_assemble(records)
}

fn short_service(t: &str) -> Option<String> {
    let s = t
        .trim_end_matches(".local")
        .trim_end_matches("._tcp")
        .trim_end_matches("._udp");
    s.strip_prefix('_').map(str::to_string)
}

/// Joins PTR, SRV, TXT and A records from all responses into one entry per device.
pub fn mdns_assemble(responses: Vec<(IpAddr, Vec<Record>)>) -> HashMap<Ipv4Addr, MdnsHost> {
    let mut host_ip: HashMap<String, Ipv4Addr> = HashMap::new();
    let mut inst_target: HashMap<String, String> = HashMap::new();
    let mut inst_txt: HashMap<String, Vec<String>> = HashMap::new();
    let mut inst_type: Vec<(String, String)> = Vec::new();
    let mut inst_sender: HashMap<String, IpAddr> = HashMap::new();
    for (from, rs) in &responses {
        for r in rs {
            match &r.data {
                RData::A(ip) => {
                    host_ip.insert(r.name.to_lowercase(), *ip);
                }
                RData::Ptr(inst) if r.name.ends_with(".local") && r.name.starts_with('_') => {
                    inst_type.push((inst.clone(), r.name.clone()));
                    inst_sender.insert(inst.clone(), *from);
                }
                RData::Srv { target } => {
                    inst_target.insert(r.name.clone(), target.to_lowercase());
                    inst_sender.entry(r.name.clone()).or_insert(*from);
                }
                RData::Txt(t) => {
                    inst_txt.insert(r.name.clone(), t.clone());
                }
                _ => {}
            }
        }
    }

    let mut out: HashMap<Ipv4Addr, MdnsHost> = HashMap::new();
    for (inst, ty) in inst_type {
        let target = inst_target.get(&inst);
        let ip = target
            .and_then(|t| host_ip.get(t).copied())
            .or_else(|| match inst_sender.get(&inst) {
                Some(IpAddr::V4(v4)) => Some(*v4),
                _ => None,
            });
        let Some(ip) = ip else { continue };
        let e = out.entry(ip).or_default();
        if let Some(t) = target {
            e.hostname
                .get_or_insert_with(|| t.trim_end_matches(".local").to_string());
        }
        if let Some(s) = short_service(&ty)
            && !e.services.contains(&s)
        {
            e.services.push(s.clone());
        }
        let label = inst
            .strip_suffix(&format!(".{ty}"))
            .unwrap_or(&inst)
            .replace("\\032", " ");
        let txt = inst_txt.get(&inst);
        let txt_val = |key: &str| {
            txt.and_then(|t| {
                t.iter()
                    .find_map(|kv| kv.strip_prefix(&format!("{key}=")).map(str::to_string))
            })
            .filter(|v| !v.is_empty())
        };
        if ty.starts_with("_device-info") {
            if let Some(m) = txt_val("model") {
                e.model = Some(m);
            }
        } else {
            // Chromecasts put the user-facing name in `fn` and the model in `md`.
            if let Some(f) = txt_val("fn") {
                e.instance = Some(f);
            } else if !ty.starts_with("_workstation") && e.instance.is_none() {
                e.instance = Some(label);
            }
            if e.model.is_none() {
                e.model = txt_val("md").or_else(|| txt_val("model")).or_else(|| txt_val("ty"));
            }
        }
    }
    for e in out.values_mut() {
        e.services.sort();
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Reverse DNS

/// Name servers from /etc/resolv.conf, if any.
pub fn system_nameservers() -> Vec<Ipv4Addr> {
    std::fs::read_to_string("/etc/resolv.conf")
        .map(|s| parse_resolv_conf(&s))
        .unwrap_or_default()
}

pub fn parse_resolv_conf(s: &str) -> Vec<Ipv4Addr> {
    s.lines()
        .filter_map(|l| l.trim().strip_prefix("nameserver"))
        .filter_map(|v| v.trim().parse().ok())
        .collect()
}

/// Looks up PTR names for many addresses at once over one socket.
pub async fn reverse_lookup(ips: &[Ipv4Addr], servers: &[Ipv4Addr], wait: Duration) -> HashMap<Ipv4Addr, String> {
    let mut out = HashMap::new();
    if ips.is_empty() || servers.is_empty() {
        return out;
    }
    let Ok(sock) = UdpSocket::bind("0.0.0.0:0").await else {
        return out;
    };
    let mut ids: HashMap<u16, Ipv4Addr> = HashMap::new();
    for (i, ip) in ips.iter().enumerate() {
        let o = ip.octets();
        let name = format!("{}.{}.{}.{}.in-addr.arpa", o[3], o[2], o[1], o[0]);
        let id = (i as u16).wrapping_add(0x4E00);
        ids.insert(id, *ip);
        let q = query(id, 0x0100, &[(&name, TYPE_PTR)]);
        for s in servers.iter().take(2) {
            let _ = sock.send_to(&q, SocketAddr::new(IpAddr::V4(*s), 53)).await;
        }
    }
    let mut buf = vec![0u8; 1500];
    let deadline = Instant::now() + wait;
    while out.len() < ips.len() {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        let Ok(Ok((n, _))) = tokio::time::timeout(left, sock.recv_from(&mut buf)).await else {
            break;
        };
        let Some((id, rs)) = parse(&buf[..n]) else { continue };
        let Some(ip) = ids.get(&id) else { continue };
        if let Some(name) = rs.iter().find_map(|r| match &r.data {
            RData::Ptr(p) => Some(p.clone()),
            _ => None,
        }) {
            out.insert(*ip, name.trim_end_matches('.').to_string());
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// NetBIOS

fn netbios_status_query(id: u16) -> Vec<u8> {
    let mut q = Vec::with_capacity(50);
    q.extend_from_slice(&id.to_be_bytes());
    q.extend_from_slice(&[0, 0, 0, 1, 0, 0, 0, 0, 0, 0]);
    // The wildcard name "*" padded with NULs, in NetBIOS first-level encoding.
    q.push(32);
    q.extend_from_slice(b"CK");
    q.extend_from_slice(&[b'A'; 30]);
    q.push(0);
    q.extend_from_slice(&[0x00, 0x21, 0x00, 0x01]);
    q
}

/// The machine name from a NetBIOS node status response.
pub fn parse_netbios_name(buf: &[u8]) -> Option<String> {
    // Header 12, name 34, type/class 4, ttl 4, rdlength 2 = 56; then the name count.
    let count = *buf.get(56)? as usize;
    for i in 0..count {
        let off = 57 + i * 18;
        let entry = buf.get(off..off + 18)?;
        let suffix = entry[15];
        let group = entry[16] & 0x80 != 0;
        if suffix == 0 && !group {
            let name = String::from_utf8_lossy(&entry[..15]).trim().to_string();
            if !name.is_empty() {
                return Some(name);
            }
        }
    }
    None
}

/// Windows machines and Samba servers answer this with their computer name.
pub async fn netbios_names(ips: &[Ipv4Addr], wait: Duration) -> HashMap<Ipv4Addr, String> {
    let mut out = HashMap::new();
    let Ok(sock) = UdpSocket::bind("0.0.0.0:0").await else {
        return out;
    };
    for (i, ip) in ips.iter().enumerate() {
        let _ = sock
            .send_to(&netbios_status_query(i as u16), SocketAddr::new(IpAddr::V4(*ip), 137))
            .await;
    }
    let mut buf = vec![0u8; 1500];
    let deadline = Instant::now() + wait;
    while out.len() < ips.len() {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        let Ok(Ok((n, from))) = tokio::time::timeout(left, sock.recv_from(&mut buf)).await else {
            break;
        };
        if let (IpAddr::V4(ip), Some(name)) = (from.ip(), parse_netbios_name(&buf[..n])) {
            out.insert(ip, name);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rr(out: &mut Vec<u8>, name: &str, ty: u16, rdata: &[u8]) {
        put_name(out, name);
        out.extend_from_slice(&ty.to_be_bytes());
        out.extend_from_slice(&1u16.to_be_bytes());
        out.extend_from_slice(&120u32.to_be_bytes());
        out.extend_from_slice(&(rdata.len() as u16).to_be_bytes());
        out.extend_from_slice(rdata);
    }

    fn name_bytes(n: &str) -> Vec<u8> {
        let mut v = Vec::new();
        put_name(&mut v, n);
        v
    }

    #[test]
    fn assembles_a_chromecast_answer() {
        let mut m = vec![0, 0, 0x84, 0, 0, 0, 0, 4, 0, 0, 0, 0];
        rr(
            &mut m,
            "_googlecast._tcp.local",
            TYPE_PTR,
            &name_bytes("Chromecast-abc._googlecast._tcp.local"),
        );
        let mut srv = vec![0, 0, 0, 0, 0x1F, 0x49];
        srv.extend(name_bytes("abc.local"));
        rr(&mut m, "Chromecast-abc._googlecast._tcp.local", TYPE_SRV, &srv);
        let txt: Vec<u8> = [b"fn=Living Room".as_slice(), b"md=Chromecast"]
            .iter()
            .flat_map(|s| std::iter::once(s.len() as u8).chain(s.iter().copied()))
            .collect();
        rr(&mut m, "Chromecast-abc._googlecast._tcp.local", TYPE_TXT, &txt);
        rr(&mut m, "abc.local", TYPE_A, &[192, 168, 1, 50]);

        let (_, rs) = parse(&m).unwrap();
        let map = mdns_assemble(vec![("192.168.1.50".parse().unwrap(), rs)]);
        let h = &map[&"192.168.1.50".parse::<Ipv4Addr>().unwrap()];
        assert_eq!(h.hostname.as_deref(), Some("abc"));
        assert_eq!(h.services, vec!["googlecast"]);
        assert_eq!(h.instance.as_deref(), Some("Living Room"));
        assert_eq!(h.model.as_deref(), Some("Chromecast"));
    }

    #[test]
    fn follows_compression_pointers() {
        let mut m = vec![0x4E, 0x00, 0x81, 0x80, 0, 1, 0, 1, 0, 0, 0, 0];
        put_name(&mut m, "5.1.168.192.in-addr.arpa");
        m.extend_from_slice(&[0, 12, 0, 1]);
        m.extend_from_slice(&[0xC0, 12, 0, 12, 0, 1, 0, 0, 0, 60]);
        let target = name_bytes("nas.fritz.box");
        m.extend_from_slice(&(target.len() as u16).to_be_bytes());
        m.extend(target);
        let (id, rs) = parse(&m).unwrap();
        assert_eq!(id, 0x4E00);
        assert_eq!(rs[0].name, "5.1.168.192.in-addr.arpa");
        assert!(matches!(&rs[0].data, RData::Ptr(p) if p == "nas.fritz.box"));
    }

    #[test]
    fn reads_netbios_name() {
        let mut m = vec![0u8; 56];
        m.push(2);
        let mut e = *b"WORKGROUP      \x00\x80\x00";
        m.extend_from_slice(&e);
        e = *b"GAMING-PC      \x00\x04\x00";
        m.extend_from_slice(&e);
        assert_eq!(parse_netbios_name(&m).as_deref(), Some("GAMING-PC"));
    }

    #[test]
    fn resolv_conf() {
        let s = "# x\nnameserver 192.168.1.1\nnameserver ::1\nsearch lan\n";
        assert_eq!(parse_resolv_conf(s), vec![Ipv4Addr::new(192, 168, 1, 1)]);
    }

    #[test]
    fn answers_carry_the_address() {
        let ip = Ipv4Addr::new(192, 168, 1, 10);
        let q = query(7, 0, &[("nexus.local", TYPE_A)]);
        assert_eq!(questions(&q).unwrap(), vec![("nexus.local".to_string(), TYPE_A)]);
        for (asked, legacy) in [(TYPE_A, Some(7)), (TYPE_A, None), (TYPE_AAAA, None)] {
            let a = address_answer("nexus.local", ip, asked, legacy);
            assert!(questions(&a).is_none(), "an answer is not a question");
            let (id, records) = parse(&a).unwrap();
            assert_eq!(id, legacy.unwrap_or(0));
            assert_eq!(records.len(), 2);
            assert!(records.iter().all(|r| r.name == "nexus.local"));
            assert!(records.iter().any(|r| matches!(r.data, RData::A(x) if x == ip)));
        }
        assert!(questions(&q[..14]).is_none());
    }
}
