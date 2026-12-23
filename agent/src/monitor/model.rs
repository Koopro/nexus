//! What the user configures: monitors, notification channels, maintenance windows and public
//! status pages. All of it lives in `data_dir/monitoring.json`.

use std::net::IpAddr;

use serde::{Deserialize, Serialize};

use super::notify::Channel;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Store {
    #[serde(default)]
    pub monitors: Vec<Monitor>,
    #[serde(default)]
    pub notifiers: Vec<Notifier>,
    #[serde(default)]
    pub maintenance: Vec<Maintenance>,
    /// Notification-only windows are separate so legacy hubs do not interpret them as
    /// planned downtime when rolling back.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub quiet_maintenance: Vec<Maintenance>,
    #[serde(default)]
    pub status_pages: Vec<StatusPage>,
    /// Language of the messages, see [`crate::lang`]. Empty means English.
    #[serde(default)]
    pub language: String,
}

// ---------------------------------------------------------------------------------------------
// Monitors

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Monitor {
    #[serde(default)]
    pub id: String,
    pub name: String,
    #[serde(flatten)]
    pub check: Check,
    /// Seconds between checks.
    #[serde(default = "default_interval")]
    pub interval: u64,
    /// Seconds before a check counts as failed.
    #[serde(default = "default_timeout")]
    pub timeout: u64,
    /// Failed checks in a row that stay "pending" before the monitor is down and alerts go out.
    #[serde(default)]
    pub retries: u32,
    #[serde(default)]
    pub paused: bool,
    /// Notifier ids that hear about this monitor going down and up.
    #[serde(default)]
    pub notifiers: Vec<String>,
}

fn default_interval() -> u64 {
    60
}
fn default_timeout() -> u64 {
    10
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Check {
    /// HTTP(S) request; optionally the body must (or must not) contain a keyword.
    Http {
        url: String,
        #[serde(default = "default_method")]
        method: String,
        #[serde(default)]
        keyword: String,
        /// Down when the keyword IS found.
        #[serde(default)]
        invert_keyword: bool,
        /// Like "200-299" or "200-299,301,401".
        #[serde(default = "default_status")]
        accepted_status: String,
        #[serde(default)]
        ignore_tls: bool,
        /// Warn this many days before the TLS certificate expires. 0 turns it off.
        #[serde(default = "default_cert_days")]
        cert_expiry_days: u32,
    },
    /// A TCP port accepts connections.
    Tcp { host: String, port: u16 },
    /// ICMP echo, through the system's `ping`.
    Ping { host: String },
    /// A DNS name resolves; optionally to an expected value.
    Dns {
        host: String,
        #[serde(default = "default_record")]
        record_type: String,
        /// Resolver IP. Empty uses the system resolver.
        #[serde(default)]
        server: String,
        /// One of the answers must equal this (case-insensitive). Empty accepts any answer.
        #[serde(default)]
        expect: String,
    },
    /// A container on one of the machines runs (and is healthy, if it has a health check).
    Docker { node: String, container: String },
}

fn default_method() -> String {
    "GET".into()
}
fn default_status() -> String {
    "200-299".into()
}
fn default_cert_days() -> u32 {
    14
}
fn default_record() -> String {
    "A".into()
}

pub const RECORD_TYPES: &[&str] = &["A", "AAAA", "CNAME", "MX", "TXT", "NS", "SRV", "CAA", "PTR", "SOA"];
const METHODS: &[&str] = &["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE", "OPTIONS"];

impl Check {
    pub fn kind(&self) -> &'static str {
        match self {
            Check::Http { keyword, .. } if !keyword.is_empty() => "keyword",
            Check::Http { .. } => "http",
            Check::Tcp { .. } => "tcp",
            Check::Ping { .. } => "ping",
            Check::Dns { .. } => "dns",
            Check::Docker { .. } => "docker",
        }
    }

    /// Short human description of what is checked, for lists and alerts.
    pub fn target(&self) -> String {
        match self {
            Check::Http { url, .. } => url.clone(),
            Check::Tcp { host, port } => format!("{host}:{port}"),
            Check::Ping { host } => host.clone(),
            Check::Dns { host, record_type, .. } => format!("{host} ({record_type})"),
            Check::Docker { node, container } => format!("{container} on {node}"),
        }
    }

    fn validate(&mut self) -> Result<(), String> {
        match self {
            Check::Http {
                url,
                method,
                accepted_status,
                cert_expiry_days,
                ..
            } => {
                *url = url.trim().into();
                let u = reqwest::Url::parse(url).map_err(|_| "URL must look like https://example.com".to_string())?;
                if !matches!(u.scheme(), "http" | "https") {
                    return Err("URL must start with http:// or https://".into());
                }
                *method = method.trim().to_uppercase();
                if !METHODS.contains(&method.as_str()) {
                    return Err(format!("method must be one of {}", METHODS.join(", ")));
                }
                if accepted_status.trim().is_empty() {
                    *accepted_status = default_status();
                }
                parse_status_ranges(accepted_status)?;
                if *cert_expiry_days > 365 {
                    return Err("certificate warning must be 365 days or less".into());
                }
            }
            Check::Tcp { host, port } => {
                *host = host.trim().into();
                valid_host(host)?;
                if *port == 0 {
                    return Err("port must be 1-65535".into());
                }
            }
            Check::Ping { host } => {
                *host = host.trim().into();
                valid_host(host)?;
            }
            Check::Dns {
                host,
                record_type,
                server,
                expect,
            } => {
                *host = host.trim().trim_end_matches('.').into();
                valid_host(host)?;
                *record_type = record_type.trim().to_uppercase();
                if !RECORD_TYPES.contains(&record_type.as_str()) {
                    return Err(format!("record type must be one of {}", RECORD_TYPES.join(", ")));
                }
                *server = server.trim().into();
                if !server.is_empty() && server.parse::<IpAddr>().is_err() {
                    return Err("DNS server must be an IP address like 1.1.1.1".into());
                }
                *expect = expect.trim().into();
            }
            Check::Docker { node, container } => {
                *node = node.trim().into();
                *container = container.trim().trim_start_matches('/').into();
                if node.is_empty() {
                    return Err("pick a machine".into());
                }
                if container.is_empty()
                    || !container
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
                {
                    return Err("container must be a container name or id".into());
                }
            }
        }
        Ok(())
    }
}

/// Host names and IP addresses only. Ping receives the host as an argument, so a leading `-`
/// must never get through, or it would be read as an option.
fn valid_host(h: &str) -> Result<(), String> {
    let ok = !h.is_empty()
        && h.len() <= 253
        && !h.starts_with('-')
        && h.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '_'));
    if ok {
        Ok(())
    } else {
        Err("host must be a host name or IP address".into())
    }
}

/// "200-299,301" → [(200,299),(301,301)].
pub fn parse_status_ranges(s: &str) -> Result<Vec<(u16, u16)>, String> {
    let err = || "accepted status codes must look like 200-299,301".to_string();
    s.split(',')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (a, b) = p.split_once('-').unwrap_or((p, p));
            let a: u16 = a.trim().parse().map_err(|_| err())?;
            let b: u16 = b.trim().parse().map_err(|_| err())?;
            if !(100..=599).contains(&a) || !(100..=599).contains(&b) || a > b {
                return Err(err());
            }
            Ok((a, b))
        })
        .collect::<Result<Vec<_>, _>>()
        .and_then(|v| if v.is_empty() { Err(err()) } else { Ok(v) })
}

impl Monitor {
    pub fn validate(&mut self, store: &Store) -> Result<(), String> {
        self.name = self.name.trim().into();
        if self.name.is_empty() || self.name.chars().count() > 100 {
            return Err("name is required (at most 100 characters)".into());
        }
        if !(20..=86_400).contains(&self.interval) {
            return Err("interval must be between 20 seconds and 24 hours".into());
        }
        if !(1..=120).contains(&self.timeout) {
            return Err("timeout must be between 1 and 120 seconds".into());
        }
        if self.timeout >= self.interval {
            self.timeout = self.interval.saturating_sub(1).max(1);
        }
        if self.retries > 10 {
            return Err("retries must be 10 or less".into());
        }
        self.notifiers.sort();
        self.notifiers.dedup();
        if let Some(n) = self
            .notifiers
            .iter()
            .find(|n| !store.notifiers.iter().any(|x| &&x.id == n))
        {
            return Err(format!("unknown notification channel {n}"));
        }
        self.check.validate()
    }
}

// ---------------------------------------------------------------------------------------------
// Notification channels

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Notifier {
    #[serde(default)]
    pub id: String,
    pub name: String,
    #[serde(flatten)]
    pub channel: Channel,
    /// Preselected for new monitors.
    #[serde(default)]
    pub default_on: bool,
}

impl Notifier {
    pub fn validate(&mut self) -> Result<(), String> {
        self.name = self.name.trim().into();
        if self.name.is_empty() || self.name.chars().count() > 100 {
            return Err("name is required (at most 100 characters)".into());
        }
        self.channel.validate()
    }
}

// ---------------------------------------------------------------------------------------------
// Maintenance windows

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Maintenance {
    #[serde(default)]
    pub id: String,
    pub title: String,
    /// Monitor ids. Empty means every monitor.
    #[serde(default)]
    pub monitors: Vec<String>,
    pub schedule: Schedule,
    #[serde(default = "yes")]
    pub enabled: bool,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Schedule {
    /// From `start` to `end`, unix seconds.
    Once { start: i64, end: i64 },
    /// Every chosen weekday (0 = Monday) from `start_minute` (minutes after midnight, in the
    /// time zone `utc_offset` minutes east of UTC) for `duration` minutes.
    Weekly {
        days: Vec<u8>,
        start_minute: u32,
        duration: u32,
        #[serde(default)]
        utc_offset: i32,
    },
}

const DAY: i64 = 86_400;

impl Schedule {
    pub fn active_at(&self, now: i64) -> bool {
        match self {
            Schedule::Once { start, end } => (*start..*end).contains(&now),
            Schedule::Weekly {
                days,
                start_minute,
                duration,
                utc_offset,
            } => {
                let off = i64::from(*utc_offset) * 60;
                let local = now + off;
                let today = local.div_euclid(DAY);
                // A window may have started on an earlier day and run past midnight.
                (0..=7).any(|back| {
                    let day = today - back;
                    // 1970-01-01 was a Thursday, so Monday = 0 is (day + 3) mod 7.
                    let weekday = (day + 3).rem_euclid(7) as u8;
                    if !days.contains(&weekday) {
                        return false;
                    }
                    let start = day * DAY + i64::from(*start_minute) * 60;
                    (start..start + i64::from(*duration) * 60).contains(&local)
                })
            }
        }
    }

    /// Unix time this window ends, if it is active at `now`.
    pub fn ends_at(&self, now: i64) -> Option<i64> {
        match self {
            Schedule::Once { end, .. } => self.active_at(now).then_some(*end),
            Schedule::Weekly { .. } => {
                if !self.active_at(now) {
                    return None;
                }
                // Walk forward a minute at a time (at most a week) to the first inactive minute.
                let mut t = now - now.rem_euclid(60) + 60;
                while t < now + 7 * DAY && self.active_at(t) {
                    t += 60;
                }
                Some(t)
            }
        }
    }
}

impl Maintenance {
    pub fn validate(&mut self, store: &Store) -> Result<(), String> {
        self.title = self.title.trim().into();
        if self.title.is_empty() || self.title.chars().count() > 120 {
            return Err("title is required (at most 120 characters)".into());
        }
        self.monitors.sort();
        self.monitors.dedup();
        if let Some(m) = self
            .monitors
            .iter()
            .find(|m| !store.monitors.iter().any(|x| &&x.id == m))
        {
            return Err(format!("unknown monitor {m}"));
        }
        match &mut self.schedule {
            Schedule::Once { start, end } => {
                if end <= start {
                    return Err("the end must be after the start".into());
                }
            }
            Schedule::Weekly {
                days,
                start_minute,
                duration,
                utc_offset,
            } => {
                days.sort_unstable();
                days.dedup();
                if days.is_empty() || days.iter().any(|d| *d > 6) {
                    return Err("pick at least one weekday".into());
                }
                if *start_minute >= 24 * 60 {
                    return Err("start time must be within the day".into());
                }
                if *duration == 0 || *duration > 7 * 24 * 60 {
                    return Err("duration must be between 1 minute and 7 days".into());
                }
                if utc_offset.abs() > 14 * 60 {
                    return Err("bad time zone offset".into());
                }
            }
        }
        Ok(())
    }

    pub fn covers(&self, monitor: &str, now: i64) -> bool {
        self.enabled
            && (self.monitors.is_empty() || self.monitors.iter().any(|m| m == monitor))
            && self.schedule.active_at(now)
    }
}

// ---------------------------------------------------------------------------------------------
// Public status pages

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StatusPage {
    /// Also the page's address: /status/{id}.
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    /// Monitor ids, in display order.
    #[serde(default)]
    pub monitors: Vec<String>,
}

impl StatusPage {
    pub fn validate(&mut self, store: &Store) -> Result<(), String> {
        self.id = self.id.trim().to_lowercase();
        if self.id.is_empty() || self.id.len() > 40 || !self.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return Err("address must be 1-40 letters, digits or dashes".into());
        }
        self.title = self.title.trim().into();
        if self.title.is_empty() || self.title.chars().count() > 120 {
            return Err("title is required (at most 120 characters)".into());
        }
        self.description = self.description.trim().into();
        if self.description.chars().count() > 1000 {
            return Err("description is too long".into());
        }
        let mut seen = std::collections::HashSet::new();
        self.monitors.retain(|m| seen.insert(m.clone()));
        if let Some(m) = self
            .monitors
            .iter()
            .find(|m| !store.monitors.iter().any(|x| &&x.id == m))
        {
            return Err(format!("unknown monitor {m}"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_ranges() {
        assert_eq!(
            parse_status_ranges("200-299, 301").unwrap(),
            vec![(200, 299), (301, 301)]
        );
        assert!(parse_status_ranges("abc").is_err());
        assert!(parse_status_ranges("300-200").is_err());
        assert!(parse_status_ranges("").is_err());
    }

    #[test]
    fn hosts_cannot_become_options() {
        assert!(valid_host("192.168.1.1").is_ok());
        assert!(valid_host("nas.local").is_ok());
        assert!(valid_host("fe80::1").is_ok());
        assert!(valid_host("-c 100 evil").is_err());
        assert!(valid_host("-f").is_err());
        assert!(valid_host("a b").is_err());
        assert!(valid_host("").is_err());
    }

    #[test]
    fn monitor_json_shape() {
        let m: Monitor =
            serde_json::from_str(r#"{"name":"Site","type":"http","url":"https://example.com","keyword":"Welcome"}"#)
                .unwrap();
        assert_eq!(m.interval, 60);
        assert_eq!(m.check.kind(), "keyword");
        let v = serde_json::to_value(&m).unwrap();
        assert_eq!(v["type"], "http");
        assert_eq!(v["accepted_status"], "200-299");
    }

    #[test]
    fn once_window() {
        let s = Schedule::Once { start: 100, end: 200 };
        assert!(!s.active_at(99));
        assert!(s.active_at(100));
        assert!(!s.active_at(200));
    }

    #[test]
    fn weekly_window_across_midnight() {
        // 2026-12-14 is a Monday. Sunday 23:00 for 2 h, at UTC+1.
        let s = Schedule::Weekly {
            days: vec![6],
            start_minute: 23 * 60,
            duration: 120,
            utc_offset: 60,
        };
        let monday_midnight_utc = 1_797_206_400; // 2026-12-14 00:00 UTC
        // Sunday 23:30 local.
        assert!(s.active_at(monday_midnight_utc - 90 * 60));
        // Monday 00:30 local.
        assert!(s.active_at(monday_midnight_utc - 30 * 60));
        // Monday 01:30 local.
        assert!(!s.active_at(monday_midnight_utc + 30 * 60));
        // Sunday 22:30 local.
        assert!(!s.active_at(monday_midnight_utc - 150 * 60));
        assert_eq!(s.ends_at(monday_midnight_utc - 30 * 60), Some(monday_midnight_utc));
    }
}
