//! What a backup plan is made of. Plans live on the hub in `data_dir/backups.json`; the machine
//! that holds the data gets a [`Spec`] when a run starts.

use serde::{Deserialize, Serialize};

use crate::monitor::notify::MASK;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Plan {
    #[serde(default)]
    pub id: String,
    pub name: String,
    /// Machine whose data is saved; it also talks to the destination.
    #[serde(default = "local")]
    pub node: String,
    #[serde(default)]
    pub items: Vec<Item>,
    pub destination: Destination,
    #[serde(default)]
    pub schedule: Schedule,
    #[serde(default)]
    pub retention: Retention,
    /// Stop the containers that use a saved volume or stack while it is copied.
    #[serde(default)]
    pub stop_containers: bool,
    /// Encrypts archives (age format, see `age.rs`). Empty leaves them readable.
    #[serde(default)]
    pub passphrase: String,
    /// Notifier ids (from monitoring) told when a run fails.
    #[serde(default)]
    pub notifiers: Vec<String>,
    /// Also tell them when a run succeeds.
    #[serde(default)]
    pub notify_success: bool,
    #[serde(default)]
    pub paused: bool,
    /// Maximum age of a successful run. Zero leaves freshness monitoring disabled.
    #[serde(default)]
    pub max_age_hours: u32,
    /// Hub-managed generation of the data being backed up and its destination.
    #[serde(default)]
    pub freshness_scope: u64,
    /// Start of every archive file name. Fixed when the plan is made, so renaming the plan
    /// keeps its archives together.
    #[serde(default)]
    pub prefix: String,
    /// Last time the plan was saved (unix seconds); the schedule counts from here until the
    /// first run.
    #[serde(default)]
    pub updated: i64,
}

fn local() -> String {
    crate::nodes::LOCAL.into()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Item {
    /// A named Docker volume.
    Volume { name: String },
    /// A compose stack's files (compose.yaml, .env and what sits next to them).
    Stack { name: String },
    /// A file or folder on the machine.
    Path { path: String },
    /// Nexus's own nexus.toml and data folder.
    Nexus,
}

impl Item {
    pub fn label(&self) -> String {
        match self {
            Item::Volume { name } => format!("volume {name}"),
            Item::Stack { name } => format!("stack {name}"),
            Item::Path { path } => path.clone(),
            Item::Nexus => "Nexus settings".into(),
        }
    }

    fn validate(&mut self) -> Result<(), String> {
        match self {
            Item::Volume { name } | Item::Stack { name } => {
                *name = name.trim().into();
                if name.is_empty() || name.contains('/') || name.starts_with('.') {
                    return Err(format!("'{name}' is not a valid name"));
                }
            }
            Item::Path { path } => {
                *path = path.trim().trim_end_matches('/').into();
                if !path.starts_with('/') || path.split('/').any(|c| c == "..") {
                    return Err(format!("'{path}' must be an absolute path like /etc/nginx"));
                }
            }
            Item::Nexus => {}
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Destination {
    /// A folder on the machine (or a share already mounted there).
    Local { path: String },
    /// Windows/Samba share, e.g. on a NAS. Mounted for each run; needs root and cifs-utils.
    Smb {
        host: String,
        share: String,
        /// Folder inside the share.
        #[serde(default)]
        path: String,
        #[serde(default)]
        username: String,
        #[serde(default)]
        password: String,
        #[serde(default)]
        domain: String,
        /// SMB protocol version for mount.cifs.
        #[serde(default = "smb_version")]
        version: String,
    },
    /// NFS export. Mounted for each run; needs root and nfs-common.
    Nfs {
        host: String,
        export: String,
        #[serde(default)]
        path: String,
        /// Extra mount options, e.g. "nfsvers=4.1".
        #[serde(default)]
        options: String,
    },
    /// Any SSH server with SFTP (most NAS systems and Linux machines).
    Sftp {
        host: String,
        #[serde(default = "ssh_port")]
        port: u16,
        username: String,
        #[serde(default)]
        password: String,
        /// OpenSSH private key (PEM text). Used instead of the password when set.
        #[serde(default)]
        private_key: String,
        #[serde(default)]
        path: String,
        /// SHA256 fingerprint of the server's host key, remembered on first contact. A
        /// different key afterwards stops the run.
        #[serde(default)]
        host_key: String,
    },
}

fn smb_version() -> String {
    "3.0".into()
}
fn ssh_port() -> u16 {
    22
}

fn no_ctrl(s: &str, what: &str) -> Result<(), String> {
    if s.chars().any(|c| c.is_control() || c == ',') {
        return Err(format!("{what} must not contain commas or control characters"));
    }
    Ok(())
}

impl Destination {
    pub fn describe(&self) -> String {
        match self {
            Destination::Local { path } => path.clone(),
            Destination::Smb { host, share, path, .. } => {
                format!("//{host}/{share}{}", sub(path))
            }
            Destination::Nfs { host, export, path, .. } => format!("{host}:{export}{}", sub(path)),
            Destination::Sftp {
                host,
                port,
                username,
                path,
                ..
            } => {
                let port = if *port == 22 { String::new() } else { format!(":{port}") };
                format!("sftp://{username}@{host}{port}{}", sub(path))
            }
        }
    }

    pub fn validate(&mut self) -> Result<(), String> {
        let host_ok = |h: &mut String| -> Result<(), String> {
            *h = h.trim().into();
            if h.is_empty() || h.contains(['/', ' ', ',']) {
                return Err("enter a host name or IP address".into());
            }
            Ok(())
        };
        let rel = |p: &mut String| -> Result<(), String> {
            *p = p.trim().trim_matches('/').into();
            if p.split('/').any(|c| c == "..") {
                return Err("the folder must not contain ..".into());
            }
            Ok(())
        };
        match self {
            Destination::Local { path } => {
                *path = path.trim().trim_end_matches('/').into();
                if !path.starts_with('/') || path.split('/').any(|c| c == "..") {
                    return Err("the folder must be an absolute path like /mnt/backup".into());
                }
            }
            Destination::Smb {
                host,
                share,
                path,
                username,
                password,
                domain,
                version,
            } => {
                host_ok(host)?;
                *share = share.trim().trim_matches('/').into();
                if share.is_empty() || share.contains('/') {
                    return Err("enter the share name, e.g. backup".into());
                }
                rel(path)?;
                no_ctrl(username, "user name")?;
                no_ctrl(domain, "domain")?;
                if password.contains(['\n', '\r']) {
                    return Err("the password must be on one line".into());
                }
                if !version.chars().all(|c| c.is_ascii_digit() || c == '.') || version.is_empty() {
                    *version = smb_version();
                }
            }
            Destination::Nfs {
                host,
                export,
                path,
                options,
            } => {
                host_ok(host)?;
                *export = export.trim().trim_end_matches('/').into();
                if !export.starts_with('/') {
                    return Err("the export must be a path like /volume1/backup".into());
                }
                rel(path)?;
                *options = options.trim().into();
                if options.chars().any(|c| c.is_whitespace() || c.is_control()) {
                    return Err("mount options are comma-separated without spaces".into());
                }
            }
            Destination::Sftp {
                host,
                port,
                username,
                password,
                private_key,
                path,
                ..
            } => {
                host_ok(host)?;
                if *port == 0 {
                    *port = 22;
                }
                *username = username.trim().into();
                if username.is_empty() {
                    return Err("enter the user name for the SSH server".into());
                }
                if password.is_empty() && private_key.trim().is_empty() {
                    return Err("enter a password or a private key".into());
                }
                *path = path.trim().trim_end_matches('/').into();
                if path.split('/').any(|c| c == "..") {
                    return Err("the folder must not contain ..".into());
                }
            }
        }
        Ok(())
    }

    fn secrets_mut(&mut self) -> Vec<&mut String> {
        match self {
            Destination::Local { .. } | Destination::Nfs { .. } => vec![],
            Destination::Smb { password, .. } => vec![password],
            Destination::Sftp {
                password, private_key, ..
            } => vec![password, private_key],
        }
    }

    /// The destination as the browser may see it.
    pub fn redacted(&self) -> Self {
        let mut d = self.clone();
        for s in d.secrets_mut() {
            if !s.is_empty() {
                *s = MASK.into();
            }
        }
        d
    }

    /// Puts stored secrets back where the browser sent the mask.
    pub fn keep_secrets(&mut self, old: Option<&Destination>) {
        let mut old = old
            .filter(|o| std::mem::discriminant(*o) == std::mem::discriminant(self))
            .cloned();
        let olds: Vec<String> = old
            .as_mut()
            .map(|o| o.secrets_mut().into_iter().map(|s| s.clone()).collect())
            .unwrap_or_default();
        for (i, s) in self.secrets_mut().into_iter().enumerate() {
            if s == MASK {
                *s = olds.get(i).cloned().unwrap_or_default();
            }
        }
        // A pinned host key only stays while the server is the same. (The browser sends it
        // back as it is, or empty after "Forget".)
        if let (
            Destination::Sftp {
                host, port, host_key, ..
            },
            Some(Destination::Sftp { host: oh, port: op, .. }),
        ) = (&mut *self, old.as_ref())
            && (host != oh || port != op)
        {
            host_key.clear();
        }
    }
}

fn sub(path: &str) -> String {
    if path.is_empty() {
        String::new()
    } else {
        format!("/{path}")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Schedule {
    /// "off" (manual only), "hours", "daily" or "weekly".
    #[serde(default = "daily")]
    pub mode: String,
    #[serde(default = "six")]
    pub every_hours: u32,
    /// "HH:MM" for daily and weekly.
    #[serde(default = "three_am")]
    pub time: String,
    /// Weekdays for weekly, 1 = Monday ... 7 = Sunday.
    #[serde(default)]
    pub days: Vec<u8>,
    /// IANA time zone the time is in, e.g. "Europe/Berlin". Empty uses the machine's.
    #[serde(default)]
    pub tz: String,
}

fn daily() -> String {
    "daily".into()
}
fn six() -> u32 {
    6
}
fn three_am() -> String {
    "03:00".into()
}

impl Default for Schedule {
    fn default() -> Self {
        Self {
            mode: daily(),
            every_hours: six(),
            time: three_am(),
            days: vec![],
            tz: String::new(),
        }
    }
}

impl Schedule {
    pub fn validate(&mut self) -> Result<(), String> {
        match self.mode.as_str() {
            "off" => {}
            "hours" => {
                if !(1..=168).contains(&self.every_hours) {
                    return Err("run every 1 to 168 hours".into());
                }
            }
            "daily" | "weekly" => {
                self.hm().ok_or("the time must look like 03:00")?;
                self.days.sort_unstable();
                self.days.dedup();
                self.days.retain(|d| (1..=7).contains(d));
                if self.mode == "weekly" && self.days.is_empty() {
                    return Err("pick at least one weekday".into());
                }
            }
            _ => return Err("unknown schedule".into()),
        }
        self.tz = self.tz.trim().into();
        if !self.tz.is_empty() && jiff::tz::TimeZone::get(&self.tz).is_err() {
            return Err(format!("unknown time zone {}", self.tz));
        }
        Ok(())
    }

    fn hm(&self) -> Option<(i8, i8)> {
        let (h, m) = self.time.split_once(':')?;
        let (h, m): (i8, i8) = (h.parse().ok()?, m.parse().ok()?);
        ((0..24).contains(&h) && (0..60).contains(&m)).then_some((h, m))
    }

    fn zone(&self) -> jiff::tz::TimeZone {
        if self.tz.is_empty() {
            jiff::tz::TimeZone::system()
        } else {
            jiff::tz::TimeZone::get(&self.tz).unwrap_or_else(|_| jiff::tz::TimeZone::system())
        }
    }

    /// The first planned run after `after` (unix seconds), if the plan runs on its own.
    pub fn next_after(&self, after: i64) -> Option<i64> {
        match self.mode.as_str() {
            "hours" => Some(after + i64::from(self.every_hours.max(1)) * 3600),
            "daily" | "weekly" => {
                let (h, m) = self.hm()?;
                let tz = self.zone();
                let start = jiff::Timestamp::from_second(after).ok()?.to_zoned_datetime(tz.clone());
                let mut date = start.date();
                for _ in 0..9 {
                    let wd = date.weekday().to_monday_one_offset() as u8;
                    if self.mode == "daily" || self.days.contains(&wd) {
                        let at = date
                            .at(h, m, 0, 0)
                            .to_zoned_datetime(tz.clone())
                            .ok()?
                            .timestamp()
                            .as_second();
                        if at > after {
                            return Some(at);
                        }
                    }
                    date = date.tomorrow().ok()?;
                }
                None
            }
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Retention {
    /// Newest archives kept; older ones are deleted after a successful run. 0 keeps all.
    #[serde(default = "seven")]
    pub keep_last: u32,
    /// Also delete archives older than this many days. 0 turns it off. The newest archive
    /// always stays.
    #[serde(default)]
    pub keep_days: u32,
}

fn seven() -> u32 {
    7
}

impl Default for Retention {
    fn default() -> Self {
        Self {
            keep_last: seven(),
            keep_days: 0,
        }
    }
}

impl Plan {
    pub fn validate(&mut self) -> Result<(), String> {
        self.name = self.name.trim().into();
        if self.name.is_empty() || self.name.chars().count() > 100 {
            return Err("name is required (at most 100 characters)".into());
        }
        if self.items.is_empty() {
            return Err("pick at least one thing to back up".into());
        }
        for i in &mut self.items {
            i.validate()?;
        }
        self.items.dedup();
        self.destination.validate()?;
        self.schedule.validate()?;
        let len = self.passphrase.chars().count();
        if len > 0 && !(MIN_PASSPHRASE..=200).contains(&len) {
            return Err(format!("the passphrase must have {MIN_PASSPHRASE} to 200 characters"));
        }
        if self.passphrase.chars().any(char::is_control) {
            return Err("the passphrase must be on one line".into());
        }
        if self.max_age_hours > 8760 {
            return Err("maximum backup age must be 0 to 8760 hours".into());
        }
        if self.node.trim().is_empty() {
            self.node = local();
        }
        Ok(())
    }

    pub fn redacted(&self) -> Self {
        let mut p = self.clone();
        p.destination = p.destination.redacted();
        if !p.passphrase.is_empty() {
            p.passphrase = MASK.into();
        }
        p
    }

    /// Puts stored secrets back where the browser sent the mask.
    pub fn keep_secrets(&mut self, old: Option<&Plan>) {
        self.destination.keep_secrets(old.map(|o| &o.destination));
        if self.passphrase == MASK {
            self.passphrase = old.map(|o| o.passphrase.clone()).unwrap_or_default();
        }
    }

    pub fn spec(&self) -> Spec {
        Spec {
            plan: self.name.clone(),
            prefix: self.prefix.clone(),
            items: self.items.clone(),
            destination: self.destination.clone(),
            retention: self.retention.clone(),
            stop_containers: self.stop_containers,
            passphrase: self.passphrase.clone(),
        }
    }
}

const MIN_PASSPHRASE: usize = 12;

/// What the machine holding the data needs for one run.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Spec {
    pub plan: String,
    pub prefix: String,
    pub items: Vec<Item>,
    pub destination: Destination,
    #[serde(default)]
    pub retention: Retention,
    #[serde(default)]
    pub stop_containers: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub passphrase: String,
}

impl Spec {
    /// The request body for a machine. A machine with an older Nexus would ignore the passphrase
    /// and write a readable archive, so an encrypted run is wrapped in a way it refuses.
    pub fn wire(&self) -> serde_json::Result<serde_json::Value> {
        let v = serde_json::to_value(self)?;
        Ok(if self.passphrase.is_empty() {
            v
        } else {
            serde_json::json!({ "encrypted": v })
        })
    }

    pub fn from_wire(mut v: serde_json::Value) -> Result<Self, String> {
        let wrapped = v.get_mut("encrypted").map(serde_json::Value::take);
        let must_encrypt = wrapped.is_some();
        let spec: Spec = serde_json::from_value(wrapped.unwrap_or(v)).map_err(|e| e.to_string())?;
        if must_encrypt && spec.passphrase.is_empty() {
            return Err("an encrypted backup needs a passphrase".into());
        }
        Ok(spec)
    }
}

/// One item to put back, and where.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RestoreItem {
    #[serde(flatten)]
    pub item: Item,
    /// Empty puts it back where it came from. Otherwise a folder (paths, stacks, Nexus) or a
    /// volume name (volumes).
    #[serde(default)]
    pub target: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RestoreSpec {
    pub destination: Destination,
    pub file: String,
    pub items: Vec<RestoreItem>,
    #[serde(default)]
    pub stop_containers: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub passphrase: String,
}

/// An archive at the destination.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Archive {
    pub name: String,
    pub size: u64,
    /// Unix seconds, from the file name.
    pub time: i64,
}

/// Added to the name of an encrypted archive.
pub const ENCRYPTED: &str = ".age";

/// Archive names are `<prefix>_<YYYY-MM-DD_HHMMSS>.tar.gz` in UTC, plus `.age` when encrypted.
pub fn archive_name(prefix: &str, t: i64) -> String {
    let ts = jiff::Timestamp::from_second(t).unwrap_or(jiff::Timestamp::UNIX_EPOCH);
    format!("{prefix}_{}.tar.gz", ts.strftime("%Y-%m-%d_%H%M%S"))
}

pub fn archive_time(prefix: &str, name: &str) -> Option<i64> {
    let stamp = name.strip_prefix(prefix)?.strip_prefix('_')?;
    let stamp = stamp.strip_suffix(ENCRYPTED).unwrap_or(stamp).strip_suffix(".tar.gz")?;
    let dt = jiff::civil::DateTime::strptime("%Y-%m-%d_%H%M%S", stamp).ok()?;
    Some(
        dt.to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .ok()?
            .timestamp()
            .as_second(),
    )
}

pub fn valid_archive_name(name: &str) -> bool {
    !name.is_empty()
        && name.strip_suffix(ENCRYPTED).unwrap_or(name).ends_with(".tar.gz")
        && !name.starts_with('.')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_encrypted_run_is_refused_by_machines_that_cannot_encrypt() {
        #[derive(Debug, Deserialize)]
        #[allow(dead_code)]
        struct Alpha5Spec {
            plan: String,
        }
        let mut spec: Spec = serde_json::from_str(
            r#"{"plan":"p","prefix":"p-1","items":[],"destination":{"type":"local","path":"/b"}}"#,
        )
        .unwrap();
        assert!(serde_json::from_value::<Alpha5Spec>(spec.wire().unwrap()).is_ok());
        assert!(spec.wire().unwrap().get("passphrase").is_none());
        spec.passphrase = "correct horse battery".into();
        let wire = spec.wire().unwrap();
        assert!(serde_json::from_value::<Alpha5Spec>(wire.clone()).is_err());
        assert_eq!(Spec::from_wire(wire).unwrap().passphrase, spec.passphrase);
        spec.passphrase.clear();
        let stripped = serde_json::json!({ "encrypted": spec.wire().unwrap() });
        assert!(Spec::from_wire(stripped).is_err());
    }

    fn sched(mode: &str, time: &str, days: Vec<u8>) -> Schedule {
        Schedule {
            mode: mode.into(),
            every_hours: 6,
            time: time.into(),
            days,
            tz: "Europe/Berlin".into(),
        }
    }

    fn at(s: &str) -> i64 {
        s.parse::<jiff::ZonedDateTime>().unwrap().timestamp().as_second()
    }

    #[test]
    fn daily_runs_at_local_time() {
        let s = sched("daily", "03:00", vec![]);
        let after = at("2026-12-17T14:00:00+01:00[Europe/Berlin]");
        assert_eq!(
            s.next_after(after),
            Some(at("2026-12-18T03:00:00+01:00[Europe/Berlin]"))
        );
        // Summer time: still 03:00 on the wall clock.
        let after = at("2026-07-01T04:00:00+02:00[Europe/Berlin]");
        assert_eq!(
            s.next_after(after),
            Some(at("2026-07-02T03:00:00+02:00[Europe/Berlin]"))
        );
    }

    #[test]
    fn weekly_picks_the_next_chosen_day() {
        // 2026-12-17 is a Thursday. Mondays and Saturdays:
        let s = sched("weekly", "22:30", vec![1, 6]);
        let after = at("2026-12-17T23:00:00+01:00[Europe/Berlin]");
        assert_eq!(
            s.next_after(after),
            Some(at("2026-12-19T22:30:00+01:00[Europe/Berlin]"))
        );
        let s = sched("weekly", "22:30", vec![4]);
        let after = at("2026-12-17T22:00:00+01:00[Europe/Berlin]");
        assert_eq!(
            s.next_after(after),
            Some(at("2026-12-17T22:30:00+01:00[Europe/Berlin]"))
        );
    }

    #[test]
    fn off_never_runs() {
        assert_eq!(sched("off", "03:00", vec![]).next_after(0), None);
        assert_eq!(sched("hours", "", vec![]).next_after(100), Some(100 + 6 * 3600));
    }

    #[test]
    fn archive_names_round_trip() {
        let n = archive_name("daily-ab12cd", 1_797_517_609);
        assert_eq!(n, "daily-ab12cd_2026-12-17_142649.tar.gz");
        assert!(valid_archive_name(&n));
        assert_eq!(archive_time("daily-ab12cd", &n), Some(1_797_517_609));
        assert_eq!(archive_time("daily", &n), None);
        assert!(!valid_archive_name("../x.tar.gz"));
        assert_eq!(
            archive_time("daily-ab12cd", &format!("{n}{ENCRYPTED}")),
            archive_time("daily-ab12cd", &n)
        );
        assert!(valid_archive_name(&format!("{n}{ENCRYPTED}")));
        assert!(!valid_archive_name("x.age"));
    }

    #[test]
    fn secrets_stay_on_the_hub() {
        let mut d = Destination::Sftp {
            host: "nas".into(),
            port: 22,
            username: "u".into(),
            password: "pw".into(),
            private_key: String::new(),
            path: "b".into(),
            host_key: "SHA256:x".into(),
        };
        let shown = d.redacted();
        let Destination::Sftp { password, .. } = &shown else {
            panic!()
        };
        assert_eq!(password, MASK);
        let mut back = shown.clone();
        back.keep_secrets(Some(&d));
        let Destination::Sftp { password, host_key, .. } = &back else {
            panic!()
        };
        assert_eq!((password.as_str(), host_key.as_str()), ("pw", "SHA256:x"));
        // Another server forgets the pinned key.
        if let Destination::Sftp { host, .. } = &mut d {
            *host = "other".into();
        }
        let mut moved = d.clone();
        moved.keep_secrets(Some(&back));
        let Destination::Sftp { host_key, .. } = &moved else {
            panic!()
        };
        assert!(host_key.is_empty());
    }

    #[test]
    fn items_are_checked() {
        assert!(Item::Path { path: "etc".into() }.validate().is_err());
        assert!(
            Item::Path {
                path: "/etc/../root".into()
            }
            .validate()
            .is_err()
        );
        assert!(Item::Volume { name: "../x".into() }.validate().is_err());
        let mut p = Item::Path {
            path: " /etc/nginx/ ".into(),
        };
        p.validate().unwrap();
        assert_eq!(
            p,
            Item::Path {
                path: "/etc/nginx".into()
            }
        );
    }
}
