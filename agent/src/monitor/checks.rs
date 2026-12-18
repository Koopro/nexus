//! Runs one check of a monitor and reports how long it took, or why it failed.

use std::{
    net::IpAddr,
    time::{Duration, Instant},
};

use hickory_resolver::{
    Resolver, TokioResolver,
    config::{NameServerConfig, ResolverConfig},
    net::runtime::TokioRuntimeProvider,
    proto::rr::RecordType,
};
use serde_json::Value;

use super::model::{Check, parse_status_ranges};
use crate::{AppState, nodes::LOCAL};

pub struct Pass {
    pub ms: u32,
    pub message: String,
    /// Days until the TLS certificate expires, for HTTPS checks.
    pub cert_days: Option<i64>,
}

pub type Outcome = Result<Pass, String>;

/// HTTP clients for checks: one that verifies certificates and one that does not.
pub struct Clients {
    strict: reqwest::Client,
    lax: reqwest::Client,
}

impl Clients {
    pub fn new() -> anyhow::Result<Self> {
        let build = |verify: bool| {
            crate::http_client(|| {
                reqwest::Client::builder()
                    .user_agent(concat!("Nexus-Monitor/", env!("CARGO_PKG_VERSION")))
                    .redirect(reqwest::redirect::Policy::limited(10))
                    .tls_info(true)
                    .tls_danger_accept_invalid_certs(!verify)
                    .connect_timeout(Duration::from_secs(10))
            })
        };
        Ok(Self {
            strict: build(true)?,
            lax: build(false)?,
        })
    }
}

pub async fn run(state: &AppState, check: &Check, timeout: Duration) -> Outcome {
    let start = Instant::now();
    let fut = async {
        match check {
            Check::Http {
                url,
                method,
                keyword,
                invert_keyword,
                accepted_status,
                ignore_tls,
                ..
            } => {
                let c = if *ignore_tls {
                    &state.monitoring.clients.lax
                } else {
                    &state.monitoring.clients.strict
                };
                http(c, url, method, keyword, *invert_keyword, accepted_status, timeout).await
            }
            Check::Tcp { host, port } => tcp(host, *port).await,
            Check::Ping { host } => ping(host, timeout).await,
            Check::Dns {
                host,
                record_type,
                server,
                expect,
            } => dns(host, record_type, server, expect, timeout).await,
            Check::Docker { node, container } => docker(state, node, container).await,
        }
    };
    let res = match tokio::time::timeout(timeout + Duration::from_millis(500), fut).await {
        Ok(r) => r,
        Err(_) => Err(format!("timed out after {} s", timeout.as_secs())),
    };
    let elapsed = start.elapsed().as_millis().min(u128::from(u32::MAX)) as u32;
    res.map(|mut p| {
        // Ping reports its own round-trip time; everything else is wall time.
        if p.ms == 0 {
            p.ms = elapsed.max(1);
        }
        p
    })
}

async fn http(
    client: &reqwest::Client,
    url: &str,
    method: &str,
    keyword: &str,
    invert: bool,
    accepted: &str,
    timeout: Duration,
) -> Outcome {
    let method = reqwest::Method::from_bytes(method.as_bytes()).map_err(|_| "bad method".to_string())?;
    let res = client
        .request(method, url)
        .timeout(timeout)
        .send()
        .await
        .map_err(|e| describe_reqwest(&e))?;
    let status = res.status().as_u16();
    let cert_days = res
        .extensions()
        .get::<reqwest::tls::TlsInfo>()
        .and_then(|t| t.peer_certificate())
        .and_then(cert_days_left);
    let ranges = parse_status_ranges(accepted).unwrap_or_else(|_| vec![(200, 299)]);
    if !ranges.iter().any(|(a, b)| (*a..=*b).contains(&status)) {
        return Err(format!("status {status}"));
    }
    if keyword.is_empty() {
        return Ok(Pass {
            ms: 0,
            message: format!("{status} {}", res.status().canonical_reason().unwrap_or(""))
                .trim()
                .into(),
            cert_days,
        });
    }
    // Keyword checks read at most 2 MB of the body.
    let mut body = Vec::new();
    let mut res = res;
    while let Some(chunk) = res.chunk().await.map_err(|e| describe_reqwest(&e))? {
        body.extend_from_slice(&chunk);
        if body.len() > 2 * 1024 * 1024 {
            break;
        }
    }
    let found = String::from_utf8_lossy(&body).contains(keyword);
    match (found, invert) {
        (true, false) => Ok(Pass {
            ms: 0,
            message: format!("{status}, found \"{keyword}\""),
            cert_days,
        }),
        (false, true) => Ok(Pass {
            ms: 0,
            message: format!("{status}, \"{keyword}\" not present"),
            cert_days,
        }),
        (false, false) => Err(format!("\"{keyword}\" not found in the page")),
        (true, true) => Err(format!("\"{keyword}\" found in the page")),
    }
}

fn describe_reqwest(e: &reqwest::Error) -> String {
    use std::error::Error;
    if e.is_timeout() {
        return "timed out".into();
    }
    // The innermost cause says the most ("connection refused", "certificate expired").
    let mut src: Option<&dyn Error> = e.source();
    let mut last = None;
    while let Some(s) = src {
        last = Some(s.to_string());
        src = s.source();
    }
    let what = if e.is_connect() {
        "could not connect"
    } else {
        "request failed"
    };
    match last {
        Some(l) => format!("{what}: {l}"),
        None => what.into(),
    }
}

fn cert_days_left(der: &[u8]) -> Option<i64> {
    let (_, cert) = x509_parser::parse_x509_certificate(der).ok()?;
    let not_after = cert.validity().not_after.timestamp();
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    Some((not_after - now).div_euclid(86_400))
}

async fn tcp(host: &str, port: u16) -> Outcome {
    let addr = if host.contains(':') && host.parse::<IpAddr>().is_ok() {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };
    tokio::net::TcpStream::connect(&addr)
        .await
        .map(|_| Pass {
            ms: 0,
            message: format!("port {port} open"),
            cert_days: None,
        })
        .map_err(|e| format!("port {port}: {e}"))
}

/// Uses the system `ping`, which works without root on current Linux distributions. The host
/// was validated not to start with `-`, and it is passed as one argument after `--`-free flags.
async fn ping(host: &str, timeout: Duration) -> Outcome {
    let secs = timeout.as_secs().max(1).to_string();
    let out = tokio::process::Command::new("ping")
        .args(["-n", "-c", "1", "-W", &secs, host])
        .kill_on_drop(true)
        .output()
        .await
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                "ping is not installed on the hub (install iputils-ping)".to_string()
            } else {
                format!("could not run ping: {e}")
            }
        })?;
    let text = String::from_utf8_lossy(&out.stdout);
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let err = err.lines().next().unwrap_or("").trim();
        return Err(if err.is_empty() {
            "no reply".into()
        } else {
            err.to_string()
        });
    }
    let ms = parse_ping_ms(&text).unwrap_or(0.0);
    Ok(Pass {
        ms: ms.round().max(1.0) as u32,
        message: format!("reply in {ms:.1} ms"),
        cert_days: None,
    })
}

fn parse_ping_ms(out: &str) -> Option<f64> {
    let i = out.find("time=")?;
    let rest = &out[i + 5..];
    let end = rest
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(rest.len());
    rest[..end].parse().ok()
}

async fn dns(host: &str, record_type: &str, server: &str, expect: &str, timeout: Duration) -> Outcome {
    let rt: RecordType = record_type.parse().map_err(|_| "bad record type".to_string())?;
    let mut builder = if server.is_empty() {
        TokioResolver::builder_tokio().map_err(|e| format!("system resolver: {e}"))?
    } else {
        let ip: IpAddr = server.parse().map_err(|_| "bad DNS server".to_string())?;
        Resolver::builder_with_config(
            ResolverConfig::from_parts(None, vec![], vec![NameServerConfig::udp_and_tcp(ip)]),
            TokioRuntimeProvider::default(),
        )
    };
    builder.options_mut().timeout = timeout;
    builder.options_mut().attempts = 1;
    builder.options_mut().cache_size = 0;
    let resolver = builder.build().map_err(|e| format!("resolver: {e}"))?;
    let lookup = resolver
        .lookup(format!("{host}."), rt)
        .await
        .map_err(|e| format!("{record_type} lookup failed: {e}"))?;
    let answers: Vec<String> = lookup
        .answers()
        .iter()
        .filter(|r| r.record_type() == rt)
        .map(|r| r.data.to_string().trim_end_matches('.').trim_matches('"').to_string())
        .collect();
    if answers.is_empty() {
        return Err(format!("no {record_type} records"));
    }
    if !expect.is_empty() {
        let want = expect.trim_end_matches('.').to_lowercase();
        if !answers.iter().any(|a| a.to_lowercase() == want) {
            return Err(format!("got {} instead of {expect}", answers.join(", ")));
        }
    }
    Ok(Pass {
        ms: 0,
        message: answers.join(", "),
        cert_days: None,
    })
}

async fn docker(state: &AppState, node: &str, container: &str) -> Outcome {
    let info: Value = if node == LOCAL {
        let d = state.docker.as_ref().ok_or("Docker is not available on this machine")?;
        let i = d.inspect_container(container, None).await.map_err(|e| match e {
            bollard::errors::Error::DockerResponseServerError { status_code: 404, .. } => {
                format!("container {container} not found")
            }
            other => format!("docker: {other}"),
        })?;
        serde_json::to_value(i).map_err(|e| e.to_string())?
    } else {
        let n = state
            .registry
            .get(node)
            .await
            .ok_or_else(|| format!("machine {node} was removed"))?;
        let res = state
            .http
            .get(format!("{}/api/v1/containers/{container}", n.url))
            .bearer_auth(&n.token)
            .send()
            .await
            .map_err(|_| format!("machine {} is unreachable", n.name))?;
        if res.status() == reqwest::StatusCode::NOT_FOUND {
            return Err(format!("container {container} not found"));
        }
        if !res.status().is_success() {
            return Err(format!("machine {} answered {}", n.name, res.status()));
        }
        res.json().await.map_err(|e| e.to_string())?
    };
    container_verdict(&info)
}

fn container_verdict(info: &Value) -> Outcome {
    let st = &info["State"];
    let status = st["Status"].as_str().unwrap_or("unknown");
    if !st["Running"].as_bool().unwrap_or(false) {
        return Err(format!("container is {status}"));
    }
    if st["Paused"].as_bool().unwrap_or(false) {
        return Err("container is paused".into());
    }
    match st["Health"]["Status"].as_str() {
        Some("unhealthy") => Err("container is unhealthy".into()),
        Some("starting") => Err("container health check is still starting".into()),
        Some(h @ "healthy") => Ok(Pass {
            ms: 0,
            message: format!("running, {h}"),
            cert_days: None,
        }),
        _ => Ok(Pass {
            ms: 0,
            message: "running".into(),
            cert_days: None,
        }),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn ping_output() {
        let linux = "64 bytes from 1.1.1.1: icmp_seq=1 ttl=57 time=12.4 ms";
        assert_eq!(parse_ping_ms(linux), Some(12.4));
        let busybox = "64 bytes from 10.0.0.1: seq=0 ttl=64 time=0.512 ms";
        assert_eq!(parse_ping_ms(busybox), Some(0.512));
        assert_eq!(parse_ping_ms("no reply"), None);
    }

    #[test]
    fn container_states() {
        assert!(container_verdict(&json!({"State": {"Status": "running", "Running": true}})).is_ok());
        assert!(container_verdict(&json!({"State": {"Status": "exited", "Running": false}})).is_err());
        let unhealthy = json!({"State": {"Status": "running", "Running": true, "Health": {"Status": "unhealthy"}}});
        assert!(container_verdict(&unhealthy).is_err());
        let healthy = json!({"State": {"Status": "running", "Running": true, "Health": {"Status": "healthy"}}});
        assert_eq!(container_verdict(&healthy).unwrap().message, "running, healthy");
    }

    #[tokio::test]
    async fn tcp_refused_is_down() {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        assert!(tcp("127.0.0.1", port).await.is_ok());
        drop(l);
        assert!(tcp("127.0.0.1", port).await.is_err());
    }
}
