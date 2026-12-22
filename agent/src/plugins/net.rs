//! Requests to a connected app. A request only goes to the connection's own address: the name
//! is resolved here, every address is checked, and the connection is pinned to exactly those
//! addresses so a DNS answer can't change between the check and the connect. A connection made
//! to a LAN address stays a LAN connection (and the reverse), link-local and cloud metadata
//! addresses are never reached, redirects are not followed, and the token goes only in the
//! header the package names.

use std::{
    net::{IpAddr, SocketAddr},
    time::Duration,
};

use reqwest::{Url, header::HeaderValue};
use serde_json::Value;

pub const TIMEOUT: Duration = Duration::from_secs(10);
pub const MAX_RESPONSE: usize = 4 * 1024 * 1024;

/// This-network, link-local (incl. 169.254.169.254), multicast, broadcast, documentation and
/// reserved ranges: never.
fn always_blocked(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            v4.is_unspecified()
                || v4.is_link_local()
                || v4.is_multicast()
                || v4.is_broadcast()
                || v4.is_documentation()
                || o[0] == 0
                || o[0] >= 240
        }
        IpAddr::V6(v6) => {
            let s = v6.segments();
            v6.is_unspecified() || v6.is_multicast() || (s[0] & 0xffc0) == 0xfe80 || (s[0] == 0x2001 && s[1] == 0x0db8)
        }
    }
}

/// Private, loopback, carrier-grade NAT, unique-local.
pub fn is_local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_private() || v4.is_loopback() || matches!(v4.octets(), [100, 64..=127, _, _]),
        IpAddr::V6(v6) => v6.is_loopback() || (v6.segments()[0] & 0xfe00) == 0xfc00,
    }
}

fn canonical(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(IpAddr::V6(v6), IpAddr::V4),
        v4 => v4,
    }
}

/// The base address of a connection: http(s), no credentials, query or fragment, plain path.
pub fn parse_base(s: &str) -> Result<Url, String> {
    let url = Url::parse(s.trim()).map_err(|_| "Not a valid address. Example: http://192.168.1.10:8096".to_string())?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("Use an http:// or https:// address.".into());
    }
    if !url.username().is_empty() || url.password().is_some() || url.query().is_some() || url.fragment().is_some() {
        return Err("The address must not contain a user name, password, ? or #.".into());
    }
    if !url
        .path()
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"/-_.".contains(&b))
    {
        return Err("The address path may only contain letters, digits, / - _ and .".into());
    }
    if url.host_str().is_none() {
        return Err("The address has no host.".into());
    }
    Ok(url)
}

/// Where a connection may go.
pub struct Target {
    pub base: Url,
    /// Fixed address for a host name (optional, set by the admin).
    pub address: Option<IpAddr>,
    /// Saved as a LAN connection.
    pub lan: bool,
    pub allow_http: bool,
}

/// Resolves the base address and checks it. Returns the addresses to pin and whether they
/// are local.
pub async fn resolve(base: &Url, address: Option<IpAddr>) -> Result<(Vec<SocketAddr>, bool), String> {
    let host = base.host_str().ok_or("no host")?.trim_matches(['[', ']']).to_owned();
    let port = base.port_or_known_default().ok_or("no port")?;
    let addrs: Vec<SocketAddr> = if let Ok(ip) = host.parse::<IpAddr>() {
        if address.is_some_and(|a| a != ip) {
            return Err("The fixed address differs from the address in the URL.".into());
        }
        vec![SocketAddr::new(ip, port)]
    } else if let Some(ip) = address {
        vec![SocketAddr::new(ip, port)]
    } else {
        tokio::time::timeout(Duration::from_secs(5), tokio::net::lookup_host((host.as_str(), port)))
            .await
            .map_err(|_| format!("Looking up {host} took too long."))?
            .map_err(|e| format!("Looking up {host} failed: {e}"))?
            .collect()
    };
    if addrs.is_empty() {
        return Err(format!("{host} has no address."));
    }
    if let Some(bad) = addrs.iter().find(|a| always_blocked(canonical(a.ip()))) {
        return Err(format!(
            "{host} resolves to {}, which Nexus never connects to.",
            bad.ip()
        ));
    }
    let local: Vec<bool> = addrs.iter().map(|a| is_local(canonical(a.ip()))).collect();
    if local.iter().any(|l| *l != local[0]) {
        return Err(format!("{host} resolves to both local and internet addresses."));
    }
    Ok((addrs, local[0]))
}

/// Whether an address is in the LAN right now, for moving old settings at startup (blocking,
/// at most 5 s). None if it doesn't resolve, mixes LAN and internet, or is never reachable.
pub fn lan_now(base: &Url) -> Option<bool> {
    use std::net::ToSocketAddrs;
    let host = base.host_str()?.trim_matches(|c| c == '[' || c == ']').to_owned();
    let port = base.port_or_known_default()?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send((host.as_str(), port).to_socket_addrs().map(|a| a.collect::<Vec<_>>()));
    });
    let addrs = rx.recv_timeout(Duration::from_secs(5)).ok()?.ok()?;
    let ips: Vec<IpAddr> = addrs.iter().map(|a| canonical(a.ip())).collect();
    if ips.is_empty() || ips.iter().any(|ip| always_blocked(*ip)) {
        return None;
    }
    let lan = is_local(ips[0]);
    ips.iter().all(|ip| is_local(*ip) == lan).then_some(lan)
}

/// The full URL for a path of the package, below the base address.
pub fn join(base: &Url, path: &str) -> Result<Url, String> {
    let (p, q) = path.split_once('?').unwrap_or((path, ""));
    let mut url = base.clone();
    url.set_path(&format!("{}{p}", base.path().trim_end_matches('/')));
    if !q.is_empty() {
        url.set_query(Some(q));
    }
    // set_path normalises; make sure nothing climbed out of the base.
    if !url.path().starts_with(base.path().trim_end_matches('/'))
        || url.host() != base.host()
        || url.port() != base.port()
    {
        return Err("bad path".into());
    }
    Ok(url)
}

/// Resolves the connection and checks it against what was saved: the same side of the LAN
/// border, and http only in the LAN when an admin agreed.
async fn checked(t: &Target) -> Result<(Vec<SocketAddr>, bool), String> {
    let (addrs, local) = resolve(&t.base, t.address).await?;
    if local != t.lan {
        return Err(if t.lan {
            "The address now resolves to the internet, not your LAN. Check the connection.".into()
        } else {
            "The address now resolves to your LAN. Save the connection again to allow that.".into()
        });
    }
    if t.base.scheme() == "http" && !(t.allow_http && local) {
        return Err("Unencrypted http is only allowed to LAN addresses, after an admin agreed.".into());
    }
    Ok((addrs, local))
}

/// Sends one request to the connection. `body` is JSON. Returns status and the parsed answer
/// (Null for an empty or non-JSON answer).
pub async fn send(
    t: &Target,
    auth: (&str, &HeaderValue),
    method: reqwest::Method,
    path: &str,
    body: Option<&Value>,
) -> Result<(u16, Value), String> {
    let (status, buf) = send_raw(t, auth, method, path, body).await?;
    Ok((status, serde_json::from_slice(&buf).unwrap_or(Value::Null)))
}

/// Like [`send`], with the answer as bytes (at most 4 MB).
pub async fn send_raw(
    t: &Target,
    auth: (&str, &HeaderValue),
    method: reqwest::Method,
    path: &str,
    body: Option<&Value>,
) -> Result<(u16, Vec<u8>), String> {
    let (addrs, local) = checked(t).await?;
    let url = join(&t.base, path)?;
    let host = t.base.host_str().unwrap_or_default().to_owned();
    let client = crate::http_client(|| {
        let mut b = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(TIMEOUT)
            .connect_timeout(Duration::from_secs(5))
            .pool_max_idle_per_host(0)
            .user_agent(concat!("Nexus/", env!("CARGO_PKG_VERSION")));
        if host.parse::<IpAddr>().is_err() {
            b = b.resolve_to_addrs(&host, &addrs);
        }
        if local {
            b = b.no_proxy();
        }
        b
    })
    .map_err(|e| format!("http client: {e}"))?;
    let mut req = client
        .request(method, url)
        .header(auth.0, auth.1.clone())
        .header("accept", "application/json");
    if let Some(b) = body {
        req = req.json(b);
    }
    let mut res = req.send().await.map_err(|e| {
        let msg = if e.is_timeout() {
            "took longer than 10 s".to_string()
        } else if e.is_connect() {
            "could not connect".to_string()
        } else {
            "failed".to_string()
        };
        format!("The request to {host} {msg}.")
    })?;
    let status = res.status().as_u16();
    if res.content_length().is_some_and(|n| n > MAX_RESPONSE as u64) {
        return Err("The answer is larger than 4 MB.".into());
    }
    let mut buf = Vec::new();
    while let Some(chunk) = res
        .chunk()
        .await
        .map_err(|_| "Reading the answer failed.".to_string())?
    {
        if buf.len() + chunk.len() > MAX_RESPONSE {
            return Err("The answer is larger than 4 MB.".into());
        }
        buf.extend_from_slice(&chunk);
    }
    Ok((status, buf))
}

/// One command over Home Assistant's WebSocket API (`/api/websocket` below the base): `auth`
/// with the token, the command, its `result`. Connects to the pinned address like [`send`].
pub async fn ha_command(t: &Target, token: &str, mut cmd: Value) -> Result<Value, String> {
    tokio::time::timeout(TIMEOUT, async {
        let (addrs, _) = checked(t).await?;
        let mut url = join(&t.base, "/api/websocket")?;
        let scheme = if t.base.scheme() == "https" { "wss" } else { "ws" };
        url.set_scheme(scheme).map_err(|_| "bad address".to_string())?;
        let tcp = tokio::net::TcpStream::connect(&addrs[..])
            .await
            .map_err(|_| "Could not connect to Home Assistant.".to_string())?;
        let config = tokio_tungstenite::tungstenite::protocol::WebSocketConfig::default()
            .max_message_size(Some(MAX_RESPONSE))
            .max_frame_size(Some(MAX_RESPONSE));
        let (mut sock, _) = tokio_tungstenite::client_async_tls_with_config(url.as_str(), tcp, Some(config), None)
            .await
            .map_err(|e| format!("Home Assistant's WebSocket API: {e}"))?;
        // auth_required -> auth -> auth_ok
        ws_read(&mut sock).await?;
        ws_send(&mut sock, serde_json::json!({ "type": "auth", "access_token": token })).await?;
        match ws_read(&mut sock).await?["type"].as_str() {
            Some("auth_ok") => {}
            _ => return Err("Home Assistant refused the token.".to_string()),
        }
        cmd["id"] = 1.into();
        ws_send(&mut sock, cmd).await?;
        let msg = loop {
            let m = ws_read(&mut sock).await?;
            if m["type"] == "result" && m["id"] == 1 {
                break m;
            }
        };
        let _ = sock.close(None).await;
        if msg["success"] == true {
            Ok(msg["result"].clone())
        } else {
            let text = msg
                .pointer("/error/message")
                .and_then(Value::as_str)
                .unwrap_or("command failed");
            Err(format!(
                "Home Assistant: {}",
                text.chars().take(200).collect::<String>()
            ))
        }
    })
    .await
    .map_err(|_| "Home Assistant took longer than 10 s.".to_string())?
}

type Socket = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn ws_read(sock: &mut Socket) -> Result<Value, String> {
    use futures_util::StreamExt;
    use tokio_tungstenite::tungstenite::Message;
    loop {
        match sock.next().await {
            Some(Ok(Message::Text(t))) => {
                return serde_json::from_str(t.as_str())
                    .map_err(|_| "Home Assistant sent something unexpected.".to_string());
            }
            Some(Ok(Message::Close(_))) | None => return Err("Home Assistant closed the connection.".into()),
            Some(Err(_)) => return Err("The WebSocket connection failed.".into()),
            Some(Ok(_)) => {}
        }
    }
}

async fn ws_send(sock: &mut Socket, v: Value) -> Result<(), String> {
    use futures_util::SinkExt;
    use tokio_tungstenite::tungstenite::Message;
    sock.send(Message::Text(v.to_string().into()))
        .await
        .map_err(|_| "The WebSocket connection failed.".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn address_classes() {
        let ip = |s: &str| canonical(s.parse::<IpAddr>().unwrap());
        for l in [
            "10.0.0.1",
            "192.168.1.1",
            "172.16.0.1",
            "127.0.0.1",
            "100.64.0.1",
            "::1",
            "fd12::1",
            "::ffff:192.168.0.1",
        ] {
            assert!(is_local(ip(l)) && !always_blocked(ip(l)), "{l}");
        }
        for p in ["140.82.112.6", "2606:4700::1111"] {
            assert!(!is_local(ip(p)) && !always_blocked(ip(p)), "{p}");
        }
        for n in [
            "169.254.169.254",
            "0.0.0.0",
            "224.0.0.1",
            "255.255.255.255",
            "fe80::1",
            "::",
            "::ffff:169.254.169.254",
            "240.0.0.1",
        ] {
            assert!(always_blocked(ip(n)), "{n}");
        }
    }

    #[test]
    fn base_addresses() {
        assert!(parse_base("http://192.168.1.10:8096").is_ok());
        assert!(parse_base("https://media.example.net/jellyfin/").is_ok());
        for bad in [
            "ftp://x",
            "https://u:p@x",
            "https://x/?a=1",
            "https://x/#a",
            "x",
            "https://x/a%2e%2e",
        ] {
            assert!(parse_base(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn join_stays_below_the_base() {
        let b = parse_base("https://h.example/jf/").unwrap();
        assert_eq!(
            join(&b, "/System/Info").unwrap().as_str(),
            "https://h.example/jf/System/Info"
        );
        assert_eq!(
            join(&b, "/Items?Recursive=true").unwrap().as_str(),
            "https://h.example/jf/Items?Recursive=true"
        );
        assert!(join(&b, "/../admin").is_err());
    }

    #[tokio::test]
    async fn resolve_refuses_blocked_and_mixed() {
        assert!(
            resolve(&parse_base("http://169.254.169.254/").unwrap(), None)
                .await
                .is_err()
        );
        assert!(
            resolve(
                &parse_base("http://10.0.0.1/").unwrap(),
                Some("10.0.0.2".parse().unwrap())
            )
            .await
            .is_err()
        );
        let (a, local) = resolve(&parse_base("http://localhost:9/").unwrap(), None)
            .await
            .unwrap();
        assert!(local && !a.is_empty());
        let (_, local) = resolve(
            &parse_base("https://nas.example/").unwrap(),
            Some("192.168.1.5".parse().unwrap()),
        )
        .await
        .unwrap();
        assert!(local);
    }
}
