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
    /// Updating Nexus itself (see selfupdate).
    #[serde(default)]
    pub update: crate::selfupdate::UpdateConfig,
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
    /// Release archives the hub hands out to machines being added, so their install is one
    /// command (`curl http://hub:8790/install.sh | sh`). Filled by the installer.
    #[serde(default = "default_dist_dir")]
    pub dist_dir: PathBuf,
    /// The hub answers to `<local_name>.local` on the LAN (mDNS), so nobody has to know its IP
    /// address. Empty turns it off.
    #[serde(default = "default_local_name")]
    pub local_name: String,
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
            dist_dir: default_dist_dir(),
            local_name: default_local_name(),
        }
    }
}

#[derive(Debug, Clone, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Features {
    /// List and control Docker containers.
    #[serde(default = "yes")]
    pub docker: bool,
    /// Create, edit and remove containers, stacks, images, volumes and networks. Needs `docker`.
    #[serde(default = "yes")]
    pub docker_manage: bool,
    /// Open interactive consoles inside containers.
    #[serde(default = "yes")]
    pub container_exec: bool,
    /// Opt in to the local, session-admin database record browser.
    #[serde(default)]
    pub database_browser: bool,
    /// Allow isolated, manually requested database recovery probes on the hub.
    #[serde(default)]
    pub restore_drill: bool,
    /// Open a shell on the host itself, as the user Nexus runs as.
    #[serde(default)]
    pub host_shell: bool,
    /// Allow reboot and shutdown.
    #[serde(default)]
    pub power: bool,
    /// No longer used: Home Assistant is a plugin since 1.0.0-alpha.5 (`plugins`). Still
    /// accepted so existing config files keep loading.
    #[serde(default, skip_serializing)]
    #[allow(dead_code)]
    pub homeassistant: Option<bool>,
    /// Make and restore backups of volumes, stacks, folders and Nexus's settings.
    #[serde(default = "yes")]
    pub backup: bool,
    /// Plugins: connect apps like Jellyfin and use them from the panel (docs/plugins.md).
    #[serde(default = "yes")]
    pub plugins: bool,
    /// List systemd services, restart them and alert when one fails.
    #[serde(default)]
    pub services: bool,
}

impl Default for Features {
    fn default() -> Self {
        Self {
            docker: true,
            docker_manage: true,
            container_exec: true,
            database_browser: false,
            restore_drill: false,
            host_shell: false,
            power: false,
            homeassistant: None,
            backup: true,
            plugins: true,
            services: false,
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
fn default_dist_dir() -> PathBuf {
    PathBuf::from("/usr/share/nexus/dist")
}
fn default_local_name() -> String {
    "nexus".into()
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
        self.update.validate()?;
        let n = &self.panel.local_name;
        if n.len() > 60 || n.starts_with('-') || !n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            bail!("panel.local_name may only use letters, digits and '-', without '.local'");
        }
        Ok(())
    }

    pub fn display_name(&self) -> String {
        self.name
            .clone()
            .or_else(|| sysinfo::System::host_name().ok())
            .unwrap_or_else(|| "nexus".into())
    }
}

/// What `nexus init` sets up: a hub serves the panel, an agent is only controlled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Role {
    Hub,
    Agent,
}

/// A first config for `nexus init`. Safe defaults: no host shell, no power control, and for a
/// hub no password, so it starts in first-run setup and the password is chosen in the browser.
pub fn initial(role: Role, token: &str, data_dir: &std::path::Path) -> anyhow::Result<String> {
    if token.len() < 32 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!("the agent token must be at least 32 hexadecimal characters");
    }
    let data_dir = data_dir.display().to_string();
    if data_dir.contains(['"', '\\', '\n']) {
        bail!("data_dir contains characters that cannot go into nexus.toml");
    }
    let panel = match role {
        Role::Hub => "enabled = true",
        Role::Agent => "enabled = false",
    };
    let s = format!(
        r#"# Written by `nexus init`. All options: deploy/nexus.example.toml in the Nexus sources.
listen = "0.0.0.0:8790"
data_dir = "{data_dir}"
agent_token = "{token}"

# Only these addresses or networks may connect (loopback always may), e.g. ["192.168.1.0/24"].
# allow_from = []

[panel]
{panel}

[features]
docker = true
container_exec = true
host_shell = false
power = false
"#
    );
    // Whatever we write must load.
    let cfg: Config = toml::from_str(&s)?;
    cfg.validate()?;
    Ok(s)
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
    fn initial_configs_load() {
        let t = "ab".repeat(32);
        let hub = parse(&initial(Role::Hub, &t, std::path::Path::new("/var/lib/nexus")).unwrap()).unwrap();
        assert!(hub.panel.enabled && hub.panel.password_hash.is_none());
        assert!(!hub.features.host_shell && !hub.features.power);
        let agent = parse(&initial(Role::Agent, &t, std::path::Path::new("/data")).unwrap()).unwrap();
        assert!(!agent.panel.enabled);
        assert_eq!(agent.data_dir, PathBuf::from("/data"));
        assert!(
            initial(
                Role::Agent,
                "not-hex-at-all-but-long-enough-0000000",
                std::path::Path::new("/d")
            )
            .is_err()
        );
        assert!(initial(Role::Agent, &t, std::path::Path::new("/d\"x")).is_err());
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
    fn local_name_is_one_plain_label() {
        let with = |n: &str| {
            parse(&format!(
                "agent_token = \"{}\"\n[panel]\nlocal_name = \"{n}\"",
                "a".repeat(64)
            ))
        };
        assert_eq!(with("home-server").unwrap().panel.local_name, "home-server");
        assert!(with("").is_ok());
        assert!(with("nexus.local").is_err());
        assert!(with("-x").is_err());
    }

    #[test]
    fn rejects_unknown_keys() {
        let s = format!("agent_token = \"{}\"\ntypo = 1", "a".repeat(64));
        assert!(parse(&s).is_err());
    }
}
