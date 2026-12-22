//! Reaching Nexus from outside the home, and machines that stand somewhere else.
//!
//! Both go through Tailscale, a private WireGuard network between a person's own devices: no
//! router ports are opened and nothing of Nexus faces the internet. This module only starts
//! Tailscale's own installer and sign-in for an admin and reports how far that is; the commands
//! are fixed and take no input from the request.

use std::{net::Ipv4Addr, process::Stdio, sync::Mutex, time::Duration};

use axum::{Json, extract::State};
use serde_json::{Value, json};
use tokio::process::Command;

use crate::{
    AppState,
    discovery::scan::interface_ips,
    error::{AppError, AppResult},
    manage::own_container_id,
    security::Cidr,
};

const INSTALLER: &str = "https://tailscale.com/install.sh";
const INSTALL_TIMEOUT: Duration = Duration::from_secs(600);
/// How long a sign-in link waits to be used.
const LOGIN_TIMEOUT: &str = "15m";

/// Whether a setup is running, and what went wrong with the last one.
struct Setup {
    running: bool,
    installing: bool,
    error: Option<String>,
}
static SETUP: Mutex<Setup> = Mutex::new(Setup {
    running: false,
    installing: false,
    error: None,
});

/// Nexus in its own Docker image, where nothing can be installed. A system container with systemd
/// (LXC on Proxmox, for example) works like a machine.
fn in_container() -> bool {
    own_container_id().is_some() && !std::path::Path::new("/run/systemd/system").is_dir()
}

/// Tailscale's address range.
fn tailnet() -> Cidr {
    Cidr::parse("100.64.0.0/10").expect("a constant")
}

/// This machine's address in its Tailscale network.
pub fn tailscale_ip() -> Option<Ipv4Addr> {
    interface_ips()
        .into_iter()
        .find(|(name, ip)| name.starts_with("tailscale") && tailnet().contains((*ip).into()))
        .map(|(_, ip)| ip)
}

/// An address anyone on the internet can call, as rented servers have.
fn is_public(ip: Ipv4Addr) -> bool {
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_documentation()
        || ip.is_multicast()
        || tailnet().contains(ip.into()))
}

/// Who can reach what this machine publishes.
pub enum Exposure {
    /// A machine at home, behind a router.
    Home,
    /// Not at home: publish on this Tailscale address only.
    Tailnet(Ipv4Addr),
    /// On the internet with nothing in front.
    Open,
}

pub fn exposure(state: &AppState) -> Exposure {
    let public = interface_ips()
        .iter()
        .any(|(n, ip)| !n.starts_with("tailscale") && is_public(*ip));
    let private_only = is_tailnet_only(&state.cfg.allow_from);
    match tailscale_ip() {
        Some(ip) if public || private_only => Exposure::Tailnet(ip),
        // Meant to be private but Tailscale is off: don't fall back to every address.
        None if public || private_only => Exposure::Open,
        _ => Exposure::Home,
    }
}

fn is_tailnet_only(allow: &[Cidr]) -> bool {
    !allow.is_empty() && allow.iter().all(|c| tailnet().covers(c))
}

/// Lets containers start on the Tailscale address before Tailscale is up after a reboot. The file
/// is for the next boot, when Docker starts before Nexus.
pub fn prepare(state: &AppState) {
    if cfg!(target_os = "linux") && !in_container() && matches!(exposure(state), Exposure::Tailnet(_)) {
        let _ = std::fs::write("/proc/sys/net/ipv4/ip_nonlocal_bind", "1");
        let file = "/etc/sysctl.d/60-nexus.conf";
        let text = "# Written by Nexus: apps are published on the Tailscale address only, which appears\n\
                    # after Docker has started.\nnet.ipv4.ip_nonlocal_bind = 1\n";
        if std::fs::read_to_string(file).ok().as_deref() != Some(text) {
            let _ = std::fs::write(file, text);
        }
    }
}

/// `tailscale status --json`, or nothing when Tailscale is missing or not running.
async fn cli_status() -> Option<Value> {
    let out = Command::new("tailscale")
        .args(["status", "--json", "--peers=false"])
        .kill_on_drop(true)
        .output();
    let out = tokio::time::timeout(Duration::from_secs(5), out).await.ok()?.ok()?;
    serde_json::from_slice(&out.stdout).ok()
}

async fn installed() -> bool {
    let run = Command::new("tailscale")
        .arg("version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    matches!(tokio::time::timeout(Duration::from_secs(5), run).await, Ok(Ok(s)) if s.success())
}

/// The parts of Tailscale's status the panel needs.
fn summary(s: &Value) -> (bool, Option<String>, Option<String>, Option<String>) {
    let text = |v: &Value| v.as_str().filter(|s| !s.is_empty()).map(str::to_owned);
    let on = s["BackendState"] == "Running";
    let name = (s["CurrentTailnet"]["MagicDNSEnabled"] == true)
        .then(|| text(&s["Self"]["DNSName"]).map(|n| n.trim_end_matches('.').to_owned()))
        .flatten();
    // Shown as a link, so nothing but https.
    let login = text(&s["AuthURL"]).filter(|u| u.starts_with("https://"));
    (on, name, login, text(&s["Self"]["KeyExpiry"]))
}

/// `GET /api/v1/remote` (admin).
pub async fn status(State(state): State<AppState>) -> Json<Value> {
    let (running, installing, error) = {
        let s = SETUP.lock().unwrap();
        (s.running, s.installing, s.error.clone())
    };
    let ip = tailscale_ip();
    let (on, name, login, expires) = cli_status().await.as_ref().map(summary).unwrap_or_default();
    // In a container there is no CLI, but on the host's network its address shows.
    let on = ip.is_some() && (on || in_container());
    let step = match () {
        () if on => "on",
        () if installing => "installing",
        () if running && login.is_some() => "login",
        () if running => "starting",
        () => "off",
    };
    Json(json!({
        "step": step,
        "container": in_container(),
        "ip": ip.filter(|_| on),
        "name": name.filter(|_| on),
        "login": login.filter(|_| step == "login"),
        "expires": expires.filter(|_| on),
        "port": state.cfg.listen.port(),
        // An address list in nexus.toml, or a loopback-only hub, that keeps these devices out.
        "blocked": state.cfg.listen.ip().is_loopback()
            || ip.is_some_and(|ip| !state.cfg.allow_from.is_empty() && !state.cfg.allow_from.iter().any(|c| c.contains(ip.into()))),
        "open": state.cfg.allow_from.is_empty()
            && !state.cfg.listen.ip().is_loopback()
            && interface_ips().iter().any(|(_, ip)| is_public(*ip)),
        // Not at home itself, so every machine it adds has to join through Tailscale.
        "away": !matches!(exposure(&state), Exposure::Home),
        "lan": crate::discovery::own_addresses().first(),
        "error": error,
    }))
}

/// `POST /api/v1/remote` (admin): installs Tailscale if needed and starts the sign-in.
pub async fn connect(State(state): State<AppState>) -> AppResult<Json<Value>> {
    if in_container() || !cfg!(target_os = "linux") {
        return Err(AppError::bad_request("Install Tailscale on the machine itself."));
    }
    {
        let mut s = SETUP.lock().unwrap();
        if s.running {
            return Ok(Json(json!({ "ok": true })));
        }
        *s = Setup {
            running: true,
            installing: false,
            error: None,
        };
    }
    tokio::spawn(async move {
        let res = run(&state).await;
        if let Err(e) = &res {
            tracing::warn!("Tailscale could not be set up: {e:#}");
        }
        prepare(&state);
        *SETUP.lock().unwrap() = Setup {
            running: false,
            installing: false,
            error: res.err().map(|e| format!("{e:#}")),
        };
    });
    Ok(Json(json!({ "ok": true })))
}

async fn run(state: &AppState) -> anyhow::Result<()> {
    if !installed().await {
        SETUP.lock().unwrap().installing = true;
        let script = state
            .http
            .get(INSTALLER)
            .timeout(Duration::from_secs(60))
            .send()
            .await?
            .error_for_status()?;
        anyhow::ensure!(
            script.url().scheme() == "https",
            "the Tailscale installer did not come over https"
        );
        let script = script.bytes().await?;
        let mut child = Command::new("sh")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        let mut stdin = child.stdin.take().expect("piped");
        let feed = async move {
            use tokio::io::AsyncWriteExt;
            let _ = stdin.write_all(&script).await;
        };
        let (_, out) = tokio::time::timeout(INSTALL_TIMEOUT, async { tokio::join!(feed, child.wait_with_output()) })
            .await
            .map_err(|_| anyhow::anyhow!("installing Tailscale took too long"))?;
        let out = out?;
        anyhow::ensure!(out.status.success(), "{}", last_lines(&out.stderr));
        SETUP.lock().unwrap().installing = false;
    }
    // The machine keeps its own DNS servers: Nexus needs only the addresses. The panel shows the
    // sign-in link from the status while this waits.
    let out = Command::new("tailscale")
        .args(["up", "--accept-dns=false", "--timeout", LOGIN_TIMEOUT])
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .output()
        .await?;
    anyhow::ensure!(out.status.success(), "{}", last_lines(&out.stderr));
    Ok(())
}

fn last_lines(err: &[u8]) -> String {
    let s = String::from_utf8_lossy(err);
    let lines: Vec<&str> = s.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    lines[lines.len().saturating_sub(4)..]
        .join(" ")
        .chars()
        .take(400)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_public_addresses_apart() {
        for ip in [
            "192.168.1.4",
            "10.0.0.1",
            "172.20.0.1",
            "100.100.1.2",
            "127.0.0.1",
            "169.254.1.1",
        ] {
            assert!(!is_public(ip.parse().unwrap()), "{ip}");
        }
        assert!(is_public("8.8.8.8".parse().unwrap()) && is_public("100.128.0.1".parse().unwrap()));
    }

    #[test]
    fn tailnet_only_needs_every_entry_inside() {
        let list = |l: &[&str]| l.iter().map(|s| Cidr::parse(s).unwrap()).collect::<Vec<_>>();
        assert!(is_tailnet_only(&list(&["100.64.0.0/10"])));
        assert!(is_tailnet_only(&list(&["100.100.1.2"])));
        assert!(!is_tailnet_only(&list(&[])));
        assert!(!is_tailnet_only(&list(&["100.64.0.0/10", "192.168.1.0/24"])));
        assert!(!is_tailnet_only(&list(&["0.0.0.0/0"])));
    }

    #[test]
    fn reads_the_status() {
        let s = json!({ "BackendState": "Running", "AuthURL": "", "CurrentTailnet": { "MagicDNSEnabled": true },
            "Self": { "DNSName": "box.tail1.ts.net.", "KeyExpiry": "2027-06-20T00:00:00Z" } });
        let (on, name, login, expires) = summary(&s);
        assert!(on && login.is_none() && expires.is_some());
        assert_eq!(name.as_deref(), Some("box.tail1.ts.net"));
        let s = json!({ "BackendState": "NeedsLogin", "AuthURL": "javascript:alert(1)" });
        assert!(summary(&s).2.is_none());
    }
}
