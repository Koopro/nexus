use std::{net::SocketAddr, path::PathBuf};

use anyhow::{Context, bail};
use serde::Deserialize;

use crate::security::Cidr;

/// Contents of `nexus.toml`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// Display name of this machine. Defaults to the host name.
    pub name: Option<String>,
    #[serde(default = "default_listen")]
    pub listen: SocketAddr,
    #[serde(default = "default_data_dir")]
    pub data_dir: PathBuf,
    /// Bearer token other Nexus hubs use to reach this node. Required.
    pub agent_token: String,
    #[serde(default)]
    pub panel: PanelConfig,
    #[serde(default)]
    pub features: Features,
    #[serde(default)]
    pub discovery: crate::discovery::DiscoveryConfig,
    /// Only these networks may connect, e.g. `["192.168.1.0/24"]`. Empty means anyone who can
    /// reach the port. Loopback is always allowed.
    #[serde(default, deserialize_with = "cidrs")]
    pub allow_from: Vec<Cidr>,
}

fn cidrs<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Cidr>, D::Error> {
    Vec::<String>::deserialize(d)?
        .iter()
        .map(|s| {
            Cidr::parse(s).ok_or_else(|| {
                serde::de::Error::custom(format!(
                    "allow_from: '{s}' is not an address or network like 192.168.1.0/24"
                ))
            })
        })
        .collect()
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PanelConfig {
    /// Serve the web panel and act as a hub for other nodes.
    #[serde(default)]
    pub enabled: bool,
    /// Argon2 hash from `nexus hash-password`. Without one the hub starts in first-run setup
    /// and the password is chosen in the browser (see setup.rs).
    pub password_hash: Option<String>,
    #[serde(default = "default_panel_dir")]
    pub dir: PathBuf,
    /// Mark the session cookie `Secure`. Turn on when the panel is served over HTTPS.
    #[serde(default)]
    pub secure_cookies: bool,
    /// Session lifetime in hours.
    #[serde(default = "default_session_hours")]
    pub session_hours: u64,
    /// Extra origins allowed to make changes with a session cookie, besides the panel's own
    /// address. Only needed for development (`pnpm dev`), e.g. `["http://localhost:3000"]`.
    #[serde(default)]
    pub allowed_origins: Vec<String>,
}

impl Default for PanelConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            password_hash: None,
            dir: default_panel_dir(),
            secure_cookies: false,
            session_hours: default_session_hours(),
            allowed_origins: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Features {
    /// List and control Docker containers.
    #[serde(default = "yes")]
    pub docker: bool,
    /// Open interactive consoles inside containers.
    #[serde(default = "yes")]
    pub container_exec: bool,
    /// Open a shell on the host itself, as the user Nexus runs as.
    #[serde(default)]
    pub host_shell: bool,
    /// Allow reboot and shutdown.
    #[serde(default)]
    pub power: bool,
    /// Find and manage Home Assistant on this machine and the network.
    #[serde(default = "yes")]
    pub homeassistant: bool,
}

impl Default for Features {
    fn default() -> Self {
        Self {
            docker: true,
            container_exec: true,
            host_shell: false,
            power: false,
            homeassistant: true,
        }
    }
}

fn yes() -> bool {
    true
}
fn default_listen() -> SocketAddr {
    "0.0.0.0:8790".parse().unwrap()
}
fn default_data_dir() -> PathBuf {
    PathBuf::from("/var/lib/nexus")
}
fn default_panel_dir() -> PathBuf {
    PathBuf::from("/usr/share/nexus/panel")
}
fn default_session_hours() -> u64 {
    24 * 7
}

impl Config {
    pub fn load(path: &std::path::Path) -> anyhow::Result<Self> {
        let raw = std::fs::read_to_string(path).with_context(|| format!("reading config {}", path.display()))?;
        let cfg: Config = toml::from_str(&raw).with_context(|| format!("parsing {}", path.display()))?;
        cfg.validate()?;
        Ok(cfg)
    }

    fn validate(&self) -> anyhow::Result<()> {
        if self.agent_token.len() < 32 {
            bail!("agent_token must be at least 32 characters. Generate one with `nexus gen-token`.");
        }
        self.discovery.validate()?;
        Ok(())
    }

    pub fn display_name(&self) -> String {
        self.name
            .clone()
            .or_else(|| sysinfo::System::host_name().ok())
            .unwrap_or_else(|| "nexus".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(s: &str) -> anyhow::Result<Config> {
        let c: Config = toml::from_str(s)?;
        c.validate()?;
        Ok(c)
    }

    #[test]
    fn minimal_agent_config_uses_safe_defaults() {
        let c = parse(&format!("agent_token = \"{}\"", "a".repeat(64))).unwrap();
        assert!(!c.panel.enabled);
        assert!(c.features.docker && c.features.container_exec);
        assert!(!c.features.host_shell && !c.features.power);
    }

    #[test]
    fn rejects_short_token() {
        assert!(parse("agent_token = \"short\"").is_err());
    }

    #[test]
    fn panel_without_password_starts_in_setup() {
        let s = format!("agent_token = \"{}\"\n[panel]\nenabled = true", "a".repeat(64));
        assert!(parse(&s).unwrap().panel.password_hash.is_none());
    }

    #[test]
    fn parses_allow_from() {
        let s = format!(
            "agent_token = \"{}\"\nallow_from = [\"192.168.1.0/24\", \"10.0.0.2\"]",
            "a".repeat(64)
        );
        assert_eq!(parse(&s).unwrap().allow_from.len(), 2);
        let bad = format!(
            "agent_token = \"{}\"\nallow_from = [\"192.168.1.0/99\"]",
            "a".repeat(64)
        );
        assert!(parse(&bad).is_err());
    }

    #[test]
    fn rejects_unknown_keys() {
        let s = format!("agent_token = \"{}\"\ntypo = 1", "a".repeat(64));
        assert!(parse(&s).is_err());
    }
}
