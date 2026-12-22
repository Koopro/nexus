//! `http://nexus.local:8790`: the hub answers to a name on the LAN, so nobody has to find out
//! its IP address. A tiny mDNS responder for this one name; it shares port 5353 with avahi or
//! systemd-resolved if they run, and only answers machines on the same network.

use std::{
    net::{IpAddr, Ipv4Addr, SocketAddr},
    sync::OnceLock,
    time::Duration,
};

use socket2::{Domain, Protocol, SockRef, Socket, Type};
use tokio::{net::UdpSocket, time::Instant};

use super::{
    dns::{self, TYPE_A, TYPE_AAAA, TYPE_ANY},
    scan::{Subnet, local_subnets},
};
use crate::{
    AppState,
    remote::{Exposure, exposure},
};

const GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);
const PORT: u16 = 5353;
/// How often to look for new or changed network addresses.
const REFRESH: Duration = Duration::from_secs(60);

static CURRENT: OnceLock<String> = OnceLock::new();

/// The name this hub answers to, like `nexus.local`, once it is settled.
pub fn current() -> Option<&'static str> {
    CURRENT.get().map(String::as_str)
}

pub fn start(state: &AppState) {
    let label = state.cfg.panel.local_name.to_ascii_lowercase();
    // For the installer, which prints the address.
    let file = state.cfg.data_dir.join("local-name");
    let _ = std::fs::remove_file(&file);
    // Reachable from this machine only: a name on the LAN would lead nowhere.
    // On a rented server there is no home network that could ask for it.
    if label.is_empty() || state.cfg.listen.ip().is_loopback() || !matches!(exposure(state), Exposure::Home) {
        return;
    }
    tokio::spawn(async move {
        let sock = match open() {
            Ok(s) => s,
            Err(e) => {
                tracing::info!("no .local name for the panel: port {PORT} is not available ({e})");
                return;
            }
        };
        let Some(name) = pick(&label).await else {
            tracing::info!("no .local name for the panel: {label}.local is taken on this network");
            return;
        };
        let _ = std::fs::write(&file, &name);
        tracing::info!("the panel is also at http://{name} on this network");
        let name = CURRENT.get_or_init(|| name);
        answer(sock, name).await;
    });
}

fn open() -> std::io::Result<UdpSocket> {
    let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    s.set_reuse_address(true)?;
    #[cfg(unix)]
    s.set_reuse_port(true)?;
    s.set_nonblocking(true)?;
    // What mDNS asks for; routers never pass this group on.
    s.set_multicast_ttl_v4(255)?;
    s.bind(&SocketAddr::from((Ipv4Addr::UNSPECIFIED, PORT)).into())?;
    UdpSocket::from_std(s.into())
}

/// `nexus.local`, or `nexus-2.local` and so on when another machine already has that name.
async fn pick(label: &str) -> Option<String> {
    for n in 1..=5 {
        let name = if n == 1 {
            format!("{label}.local")
        } else {
            format!("{label}-{n}.local")
        };
        let found = dns::mdns_resolve(&name, Duration::from_millis(800)).await;
        let own = local_subnets();
        // Ourselves through avahi, on a machine whose host name is the same, is fine.
        if found.iter().all(|ip| own.iter().any(|s| s.addr == *ip)) {
            return Some(name);
        }
    }
    None
}

async fn answer(sock: UdpSocket, name: &str) {
    let mut nets: Vec<Subnet> = vec![];
    let mut joined: Vec<Ipv4Addr> = vec![];
    let mut next = Instant::now();
    let mut buf = vec![0u8; 9000];
    loop {
        if Instant::now() >= next {
            next = Instant::now() + REFRESH;
            nets = tokio::task::spawn_blocking(local_subnets).await.unwrap_or_default();
            // Dropped addresses leave the list, so one that comes back is joined again.
            joined.retain(|a| nets.iter().any(|n| n.addr == *a));
            for n in &nets {
                if !joined.contains(&n.addr) {
                    let _ = sock.join_multicast_v4(GROUP, n.addr);
                    joined.push(n.addr);
                }
            }
        }
        let (len, from) = match tokio::time::timeout_at(next, sock.recv_from(&mut buf)).await {
            Ok(Ok(x)) => x,
            Ok(Err(_)) => {
                tokio::time::sleep(Duration::from_secs(1)).await;
                continue;
            }
            Err(_) => continue,
        };
        let IpAddr::V4(src) = from.ip() else { continue };
        // Only for machines on one of our networks, with the address they can reach.
        let Some(net) = nets.iter().find(|n| n.contains(src)) else {
            continue;
        };
        let Some(asked) = dns::questions(&buf[..len]).and_then(|q| {
            q.into_iter()
                .find(|(n, t)| n.eq_ignore_ascii_case(name) && matches!(*t, TYPE_A | TYPE_AAAA | TYPE_ANY))
        }) else {
            continue;
        };
        // A query from another port comes from a simple client that wants a direct answer.
        let legacy = (from.port() != PORT).then(|| u16::from_be_bytes([buf[0], buf[1]]));
        let msg = dns::address_answer(name, net.addr, asked.1, legacy);
        if legacy.is_some() {
            let _ = sock.send_to(&msg, from).await;
        } else {
            let _ = SockRef::from(&sock).set_multicast_if_v4(&net.addr);
            let _ = sock.send_to(&msg, (GROUP, PORT)).await;
        }
    }
}
