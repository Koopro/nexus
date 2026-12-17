//! A tiny SNMPv2c client: GET and GETBULK walks, enough to recognise switches and routers and to
//! read who is plugged into which port (BRIDGE-MIB forwarding table and LLDP neighbours).

use std::{net::Ipv4Addr, time::Duration};

use tokio::net::UdpSocket;

pub type Oid = Vec<u32>;

pub const SYS_DESCR: &str = "1.3.6.1.2.1.1.1.0";
pub const SYS_NAME: &str = "1.3.6.1.2.1.1.5.0";
pub const IP_FORWARDING: &str = "1.3.6.1.2.1.4.1.0";
pub const DOT1D_BASE_NUM_PORTS: &str = "1.3.6.1.2.1.17.1.2.0";
/// dot1dTpFdbPort: MAC (6 index arcs) -> bridge port.
pub const DOT1D_TP_FDB_PORT: &str = "1.3.6.1.2.1.17.4.3.1.2";
/// dot1qTpFdbPort: VLAN/FDB id + MAC -> bridge port. Most current switches fill only this one.
pub const DOT1Q_TP_FDB_PORT: &str = "1.3.6.1.2.1.17.7.1.2.2.1.2";
/// lldpRemChassisId: timeMark.localPort.index -> chassis id (a MAC for most devices).
pub const LLDP_REM_CHASSIS_ID: &str = "1.0.8802.1.1.2.1.4.1.1.5";
/// lldpRemSysName: timeMark.localPort.index -> neighbour's system name.
pub const LLDP_REM_SYS_NAME: &str = "1.0.8802.1.1.2.1.4.1.1.9";

pub fn oid(s: &str) -> Oid {
    s.split('.').filter_map(|p| p.parse().ok()).collect()
}

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Int(i64),
    Bytes(Vec<u8>),
    Oid(Oid),
    Ip(Ipv4Addr),
    Unsigned(u64),
    Null,
    /// noSuchObject, noSuchInstance or endOfMibView.
    Missing,
    EndOfMib,
}

impl Value {
    pub fn text(&self) -> Option<String> {
        match self {
            Value::Bytes(b) => {
                let s = String::from_utf8_lossy(b)
                    .trim_matches(char::from(0))
                    .trim()
                    .to_string();
                (!s.is_empty()).then_some(s)
            }
            Value::Oid(o) => Some(o.iter().map(u32::to_string).collect::<Vec<_>>().join(".")),
            Value::Int(i) => Some(i.to_string()),
            Value::Unsigned(u) => Some(u.to_string()),
            _ => None,
        }
    }
    pub fn int(&self) -> Option<i64> {
        match self {
            Value::Int(i) => Some(*i),
            Value::Unsigned(u) => i64::try_from(*u).ok(),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// BER

fn put_len(out: &mut Vec<u8>, len: usize) {
    if len < 0x80 {
        out.push(len as u8);
    } else {
        let bytes = len.to_be_bytes();
        let skip = bytes.iter().take_while(|&&b| b == 0).count();
        out.push(0x80 | (bytes.len() - skip) as u8);
        out.extend_from_slice(&bytes[skip..]);
    }
}

fn tlv(tag: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    put_len(&mut out, body.len());
    out.extend_from_slice(body);
    out
}

fn int(v: i64) -> Vec<u8> {
    let bytes = v.to_be_bytes();
    let mut i = 0;
    while i < 7 && ((bytes[i] == 0 && bytes[i + 1] & 0x80 == 0) || (bytes[i] == 0xFF && bytes[i + 1] & 0x80 != 0)) {
        i += 1;
    }
    tlv(0x02, &bytes[i..])
}

fn oid_bytes(o: &[u32]) -> Vec<u8> {
    let mut body = Vec::new();
    if o.len() >= 2 {
        body.push((o[0] * 40 + o[1]) as u8);
    }
    for &arc in o.iter().skip(2) {
        let mut stack = vec![(arc & 0x7F) as u8];
        let mut a = arc >> 7;
        while a > 0 {
            stack.push((a & 0x7F) as u8 | 0x80);
            a >>= 7;
        }
        body.extend(stack.iter().rev());
    }
    tlv(0x06, &body)
}

/// Builds a v2c request. `pdu` is 0xA0 (get) or 0xA5 (getbulk, with `max_rep` repetitions).
pub fn request(community: &str, pdu: u8, id: i32, oids: &[Oid], max_rep: i64) -> Vec<u8> {
    let vbs: Vec<u8> = oids
        .iter()
        .flat_map(|o| {
            let mut vb = oid_bytes(o);
            vb.extend_from_slice(&[0x05, 0x00]);
            tlv(0x30, &vb)
        })
        .collect();
    let mut p = int(id as i64);
    if pdu == 0xA5 {
        p.extend(int(0));
        p.extend(int(max_rep));
    } else {
        p.extend(int(0));
        p.extend(int(0));
    }
    p.extend(tlv(0x30, &vbs));
    let mut msg = int(1); // version 2c
    msg.extend(tlv(0x04, community.as_bytes()));
    msg.extend(tlv(pdu, &p));
    tlv(0x30, &msg)
}

struct Reader<'a> {
    b: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(b: &'a [u8]) -> Self {
        Self { b, pos: 0 }
    }
    fn next(&mut self) -> Option<(u8, &'a [u8])> {
        let tag = *self.b.get(self.pos)?;
        let mut len = *self.b.get(self.pos + 1)? as usize;
        let mut p = self.pos + 2;
        if len & 0x80 != 0 {
            let n = len & 0x7F;
            if n > 4 {
                return None;
            }
            len = 0;
            for _ in 0..n {
                len = (len << 8) | *self.b.get(p)? as usize;
                p += 1;
            }
        }
        let body = self.b.get(p..p + len)?;
        self.pos = p + len;
        Some((tag, body))
    }
}

fn read_int(b: &[u8]) -> i64 {
    let mut v: i64 = if b.first().is_some_and(|x| x & 0x80 != 0) {
        -1
    } else {
        0
    };
    for &x in b.iter().take(8) {
        v = (v << 8) | x as i64;
    }
    v
}

fn read_oid(b: &[u8]) -> Oid {
    let mut out = Vec::new();
    if let Some(&first) = b.first() {
        out.push((first / 40) as u32);
        out.push((first % 40) as u32);
    }
    let mut acc: u32 = 0;
    for &x in b.iter().skip(1) {
        acc = (acc << 7) | (x & 0x7F) as u32;
        if x & 0x80 == 0 {
            out.push(acc);
            acc = 0;
        }
    }
    out
}

/// Parses a response into (request id, error status, varbinds).
pub type Response = (i32, i64, Vec<(Oid, Value)>);

pub fn parse_response(buf: &[u8]) -> Option<Response> {
    let (tag, msg) = Reader::new(buf).next()?;
    if tag != 0x30 {
        return None;
    }
    let mut r = Reader::new(msg);
    r.next()?; // version
    r.next()?; // community
    let (pdu_tag, pdu) = r.next()?;
    if pdu_tag != 0xA2 {
        return None;
    }
    let mut p = Reader::new(pdu);
    let id = read_int(p.next()?.1) as i32;
    let status = read_int(p.next()?.1);
    p.next()?; // error index
    let (_, vbl) = p.next()?;
    let mut vbs = Vec::new();
    let mut list = Reader::new(vbl);
    while let Some((_, vb)) = list.next() {
        let mut v = Reader::new(vb);
        let (_, o) = v.next()?;
        let (t, val) = v.next()?;
        let value = match t {
            0x02 => Value::Int(read_int(val)),
            0x04 => Value::Bytes(val.to_vec()),
            0x05 => Value::Null,
            0x06 => Value::Oid(read_oid(val)),
            0x40 if val.len() == 4 => Value::Ip(Ipv4Addr::new(val[0], val[1], val[2], val[3])),
            0x41..=0x43 | 0x46 => Value::Unsigned(read_int(&[&[0u8][..], val].concat()) as u64),
            0x82 => Value::EndOfMib,
            _ => Value::Missing,
        };
        vbs.push((read_oid(o), value));
    }
    Some((id, status, vbs))
}

// ---------------------------------------------------------------------------------------------
// Client

pub struct Client {
    sock: UdpSocket,
    community: String,
    timeout: Duration,
    next_id: i32,
}

impl Client {
    pub async fn connect(ip: Ipv4Addr, community: &str, timeout: Duration) -> std::io::Result<Self> {
        let sock = UdpSocket::bind("0.0.0.0:0").await?;
        sock.connect((ip, 161)).await?;
        Ok(Self {
            sock,
            community: community.to_string(),
            timeout,
            next_id: rand::random::<u16>() as i32,
        })
    }

    async fn round_trip(&mut self, pdu: u8, oids: &[Oid], max_rep: i64) -> Option<Vec<(Oid, Value)>> {
        let mut buf = vec![0u8; 65_535];
        for _attempt in 0..2 {
            self.next_id = self.next_id.wrapping_add(1);
            let id = self.next_id;
            self.sock
                .send(&request(&self.community, pdu, id, oids, max_rep))
                .await
                .ok()?;
            let deadline = tokio::time::Instant::now() + self.timeout;
            loop {
                let left = deadline.saturating_duration_since(tokio::time::Instant::now());
                match tokio::time::timeout(left, self.sock.recv(&mut buf)).await {
                    Ok(Ok(n)) => match parse_response(&buf[..n]) {
                        Some((rid, 0, vbs)) if rid == id => return Some(vbs),
                        Some((rid, _, _)) if rid == id => return None,
                        _ => continue,
                    },
                    // ICMP port unreachable: nothing listens, so don't retry.
                    Ok(Err(_)) => return None,
                    Err(_) => break,
                }
            }
        }
        None
    }

    pub async fn get(&mut self, oids: &[&str]) -> Option<Vec<Value>> {
        let o: Vec<Oid> = oids.iter().map(|s| oid(s)).collect();
        let vbs = self.round_trip(0xA0, &o, 0).await?;
        Some(vbs.into_iter().map(|(_, v)| v).collect())
    }

    /// All rows under `prefix`, as (index arcs after the prefix, value). Stops after `limit` rows.
    pub async fn walk(&mut self, prefix: &str, limit: usize) -> Vec<(Oid, Value)> {
        let base = oid(prefix);
        let mut cur = base.clone();
        let mut out = Vec::new();
        while out.len() < limit {
            let Some(vbs) = self.round_trip(0xA5, std::slice::from_ref(&cur), 40).await else {
                break;
            };
            if vbs.is_empty() {
                break;
            }
            let mut done = false;
            for (o, v) in vbs {
                if !o.starts_with(&base) || matches!(v, Value::EndOfMib) || o <= cur {
                    done = true;
                    break;
                }
                cur = o.clone();
                out.push((o[base.len()..].to_vec(), v));
            }
            if done {
                break;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_oids_and_ints() {
        assert_eq!(
            oid_bytes(&oid("1.3.6.1.2.1.1.5.0")),
            vec![6, 8, 0x2B, 6, 1, 2, 1, 1, 5, 0]
        );
        assert_eq!(oid_bytes(&oid("1.0.8802")), vec![6, 3, 40, 0xC4, 0x62]);
        assert_eq!(int(0), vec![2, 1, 0]);
        assert_eq!(int(128), vec![2, 2, 0, 128]);
        assert_eq!(int(-1), vec![2, 1, 0xFF]);
        assert_eq!(read_oid(&oid_bytes(&oid("1.0.8802.1.1"))[2..]), oid("1.0.8802.1.1"));
    }

    #[test]
    fn parses_a_response() {
        // Response to GET sysName.0 = "core-switch", built with the same encoder.
        let mut vb = oid_bytes(&oid(SYS_NAME));
        vb.extend(tlv(0x04, b"core-switch"));
        let mut p = int(77);
        p.extend(int(0));
        p.extend(int(0));
        p.extend(tlv(0x30, &tlv(0x30, &vb)));
        let mut msg = int(1);
        msg.extend(tlv(0x04, b"public"));
        msg.extend(tlv(0xA2, &p));
        let pkt = tlv(0x30, &msg);

        let (id, status, vbs) = parse_response(&pkt).unwrap();
        assert_eq!((id, status), (77, 0));
        assert_eq!(vbs[0].0, oid(SYS_NAME));
        assert_eq!(vbs[0].1.text().as_deref(), Some("core-switch"));
    }

    #[test]
    fn request_has_community_and_bulk_fields() {
        let r = request("public", 0xA5, 1, &[oid(DOT1D_TP_FDB_PORT)], 40);
        assert_eq!(r[0], 0x30);
        assert!(r.windows(6).any(|w| w == b"public"));
        assert!(r.contains(&0xA5));
    }
}
