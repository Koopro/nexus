//! Notification channels: where "down" and "up again" alerts go.
//!
//! Secrets (tokens, passwords, webhook URLs) never go back to the browser. The panel gets
//! [`MASK`] in their place and sends it back unchanged to keep the stored value.

use std::time::Duration;

use lettre::{
    AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor, message::header::ContentType,
    transport::smtp::authentication::Credentials,
};
use serde::{Deserialize, Serialize};
use serde_json::json;

pub const MASK: &str = "••••••••";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Channel {
    Ntfy {
        #[serde(default = "default_ntfy")]
        server: String,
        topic: String,
        /// Access token for protected topics.
        #[serde(default)]
        token: String,
        /// 1-5. Down alerts use this, up alerts one lower.
        #[serde(default = "default_priority")]
        priority: u8,
    },
    Discord {
        webhook_url: String,
    },
    Telegram {
        bot_token: String,
        chat_id: String,
    },
    Gotify {
        server: String,
        token: String,
    },
    Email {
        host: String,
        #[serde(default = "default_smtp_port")]
        port: u16,
        /// "starttls", "tls" (implicit, usually port 465) or "none".
        #[serde(default = "default_security")]
        security: String,
        #[serde(default)]
        username: String,
        #[serde(default)]
        password: String,
        from: String,
        to: String,
    },
    /// POSTs JSON to any URL.
    Webhook {
        url: String,
    },
    /// Every phone and browser that signed up, see `crate::push`.
    Push {},
}

fn default_ntfy() -> String {
    "https://ntfy.sh".into()
}
fn default_priority() -> u8 {
    4
}
fn default_smtp_port() -> u16 {
    587
}
fn default_security() -> String {
    "starttls".into()
}

fn http_url(s: &mut String, what: &str) -> Result<(), String> {
    *s = s.trim().trim_end_matches('/').into();
    match reqwest::Url::parse(s) {
        Ok(u) if matches!(u.scheme(), "http" | "https") => Ok(()),
        _ => Err(format!("{what} must start with http:// or https://")),
    }
}

impl Channel {
    pub fn validate(&mut self) -> Result<(), String> {
        match self {
            Channel::Ntfy {
                server,
                topic,
                priority,
                ..
            } => {
                http_url(server, "server")?;
                *topic = topic.trim().into();
                if topic.is_empty()
                    || !topic
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
                {
                    return Err("topic may only use letters, digits, - and _".into());
                }
                if !(1..=5).contains(priority) {
                    return Err("priority must be 1-5".into());
                }
            }
            Channel::Discord { webhook_url } => {
                if webhook_url != MASK {
                    http_url(webhook_url, "webhook URL")?;
                }
            }
            Channel::Telegram { bot_token, chat_id } => {
                *bot_token = bot_token.trim().into();
                *chat_id = chat_id.trim().into();
                if bot_token.is_empty() || chat_id.is_empty() {
                    return Err("bot token and chat id are required".into());
                }
                if bot_token != MASK
                    && !bot_token
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, ':' | '_' | '-'))
                {
                    return Err("that does not look like a bot token".into());
                }
            }
            Channel::Gotify { server, token } => {
                http_url(server, "server")?;
                if token.trim().is_empty() {
                    return Err("app token is required".into());
                }
            }
            Channel::Email {
                host,
                port,
                security,
                from,
                to,
                ..
            } => {
                *host = host.trim().into();
                if host.is_empty() {
                    return Err("SMTP server is required".into());
                }
                if *port == 0 {
                    return Err("port must be 1-65535".into());
                }
                if !matches!(security.as_str(), "starttls" | "tls" | "none") {
                    return Err("security must be starttls, tls or none".into());
                }
                from.parse::<lettre::message::Mailbox>()
                    .map_err(|_| "sender must be an email address".to_string())?;
                for addr in to.split(',') {
                    addr.trim()
                        .parse::<lettre::message::Mailbox>()
                        .map_err(|_| format!("'{}' is not an email address", addr.trim()))?;
                }
            }
            Channel::Webhook { url } => {
                if url != MASK {
                    http_url(url, "URL")?;
                }
            }
            Channel::Push {} => {}
        }
        Ok(())
    }

    fn secrets_mut(&mut self) -> Vec<&mut String> {
        match self {
            Channel::Ntfy { token, .. } => vec![token],
            Channel::Discord { webhook_url } => vec![webhook_url],
            Channel::Telegram { bot_token, .. } => vec![bot_token],
            Channel::Gotify { token, .. } => vec![token],
            Channel::Email { password, .. } => vec![password],
            // The URL may carry a token in its path or query.
            Channel::Webhook { url } => vec![url],
            Channel::Push {} => vec![],
        }
    }

    /// The channel as the browser may see it.
    pub fn redacted(&self) -> Self {
        let mut c = self.clone();
        for s in c.secrets_mut() {
            if !s.is_empty() {
                *s = MASK.into();
            }
        }
        c
    }

    /// Puts stored secrets back where the browser sent [`MASK`].
    pub fn keep_secrets(&mut self, old: Option<&Channel>) {
        let same_kind = old.is_some_and(|o| std::mem::discriminant(o) == std::mem::discriminant(self));
        let mut old = old.cloned();
        let olds: Vec<String> = match (&mut old, same_kind) {
            (Some(o), true) => o.secrets_mut().into_iter().map(|s| s.clone()).collect(),
            _ => Vec::new(),
        };
        for (i, s) in self.secrets_mut().into_iter().enumerate() {
            if s == MASK {
                *s = olds.get(i).cloned().unwrap_or_default();
            }
        }
    }
}

/// One alert, sent to every channel of the monitor.
#[derive(Debug, Clone)]
pub struct Alert {
    pub event: Event,
    pub monitor_id: String,
    pub monitor: String,
    pub kind: &'static str,
    pub target: String,
    pub message: String,
    pub time: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Down,
    Up,
    CertExpiring,
    /// A device alert rule fired (high CPU, full disk, machine offline, ...).
    DeviceAlert,
    DeviceResolved,
    Test,
    BackupFailed,
    BackupOk,
    /// Something to know about, not a problem (e.g. a container was updated). Title in `monitor`.
    Notice,
    /// Something went wrong outside uptime checks (e.g. an update was rolled back). Title in `monitor`.
    Warning,
    /// The weekly report. Title in `monitor`.
    Report,
}

impl Alert {
    pub fn title(&self) -> String {
        match self.event {
            Event::Down => tr!("🔴 {} is down", "🔴 {} ist ausgefallen", self.monitor),
            Event::Up => tr!("✅ {} is up", "✅ {} ist wieder da", self.monitor),
            Event::CertExpiring => tr!(
                "⚠️ {}: certificate expires soon",
                "⚠️ {}: Zertifikat läuft bald ab",
                self.monitor
            ),
            Event::DeviceAlert => format!("⚠️ {}", self.monitor),
            Event::DeviceResolved => format!("✅ {}", self.monitor),
            Event::Test => tr!("Nexus test notification", "Testnachricht von Nexus"),
            Event::BackupFailed => tr!("🔴 Backup {} failed", "🔴 Backup {} fehlgeschlagen", self.monitor),
            Event::BackupOk => tr!("✅ Backup {} done", "✅ Backup {} fertig", self.monitor),
            Event::Notice | Event::Warning | Event::Report => self.monitor.clone(),
        }
    }
    /// Down and device alerts get the channel's full priority, everything else one less.
    pub fn urgent(&self) -> bool {
        matches!(self.event, Event::Down | Event::DeviceAlert | Event::BackupFailed)
    }
    pub fn body(&self) -> String {
        if self.event == Event::Test {
            return tr!(
                "If you can read this, alerts from Nexus will reach you here.",
                "Wenn du das liest, kommen Alerts von Nexus hier an."
            );
        }
        format!("{}\n{}", self.message, self.target)
    }
    fn event_name(&self) -> &'static str {
        match self.event {
            Event::Down => "down",
            Event::Up => "up",
            Event::CertExpiring => "cert_expiring",
            Event::DeviceAlert => "device_alert",
            Event::DeviceResolved => "device_resolved",
            Event::Test => "test",
            Event::BackupFailed => "backup_failed",
            Event::BackupOk => "backup_ok",
            Event::Notice => "notice",
            Event::Warning => "warning",
            Event::Report => "report",
        }
    }
}

pub async fn send(state: &crate::AppState, channel: &Channel, alert: &Alert) -> Result<(), String> {
    let http = &state.http;
    let res = match channel {
        Channel::Ntfy {
            server,
            topic,
            token,
            priority,
        } => {
            let prio = if alert.urgent() { *priority } else { priority.saturating_sub(1).max(1) };
            let tags = match alert.event {
                Event::Down => "rotating_light",
                Event::Up => "white_check_mark",
                Event::CertExpiring | Event::DeviceAlert | Event::Warning => "warning",
                Event::DeviceResolved => "white_check_mark",
                Event::Test => "bell",
                Event::BackupFailed => "floppy_disk,x",
                Event::BackupOk => "floppy_disk",
                Event::Notice => "arrow_up",
                Event::Report => "clipboard",
            };
            let mut req = http.post(server).json(&json!({
                "topic": topic,
                "title": alert.title(),
                "message": alert.body(),
                "priority": prio,
                "tags": [tags],
            }));
            if !token.is_empty() {
                req = req.bearer_auth(token);
            }
            req.send().await
        }
        Channel::Discord { webhook_url } => {
            let color = match alert.event {
                Event::Down | Event::BackupFailed => 0xdc2626,
                Event::Up | Event::DeviceResolved | Event::BackupOk => 0x16a34a,
                _ => 0xf59e0b,
            };
            http.post(webhook_url)
                .json(&json!({
                    "username": "Nexus",
                    "embeds": [{
                        "title": alert.title(),
                        "description": alert.body(),
                        "color": color,
                        "timestamp": rfc3339(alert.time),
                    }],
                }))
                .send()
                .await
        }
        Channel::Telegram { bot_token, chat_id } => {
            http.post(format!("https://api.telegram.org/bot{bot_token}/sendMessage"))
                .json(&json!({
                    "chat_id": chat_id,
                    "text": format!("{}\n{}", alert.title(), alert.body()),
                    "disable_web_page_preview": true,
                }))
                .send()
                .await
        }
        Channel::Gotify { server, token } => {
            http.post(format!("{server}/message"))
                .header("X-Gotify-Key", token)
                .json(&json!({
                    "title": alert.title(),
                    "message": alert.body(),
                    "priority": if alert.urgent() { 8 } else { 4 },
                }))
                .send()
                .await
        }
        Channel::Webhook { url } => {
            http.post(url)
                .json(&json!({
                    "event": alert.event_name(),
                    "monitor": { "id": alert.monitor_id, "name": alert.monitor, "type": alert.kind, "target": alert.target },
                    "title": alert.title(),
                    "message": alert.message,
                    "time": rfc3339(alert.time),
                }))
                .send()
                .await
        }
        Channel::Push {} => return crate::push::send(state, alert, None).await,
        Channel::Email {
            host,
            port,
            security,
            username,
            password,
            from,
            to,
        } => return send_mail(host, *port, security, username, password, from, to, alert).await,
    };
    let res = res.map_err(|e| format!("could not reach the service: {}", without_url(&e)))?;
    if res.status().is_success() {
        Ok(())
    } else {
        let status = res.status();
        let text = res.text().await.unwrap_or_default();
        Err(format!(
            "the service answered {status}: {}",
            text.chars().take(200).collect::<String>()
        ))
    }
}

/// reqwest errors include the URL, which may hold a token (Telegram, Discord, webhooks).
fn without_url(e: &reqwest::Error) -> String {
    let mut s = e.to_string();
    if let Some(u) = e.url() {
        s = s.replace(u.as_str(), "the service");
    }
    s
}

#[allow(clippy::too_many_arguments)]
async fn send_mail(
    host: &str,
    port: u16,
    security: &str,
    username: &str,
    password: &str,
    from: &str,
    to: &str,
    alert: &Alert,
) -> Result<(), String> {
    let mut msg = Message::builder()
        .from(from.parse().map_err(|_| "bad sender address")?)
        .subject(alert.title())
        .header(ContentType::TEXT_PLAIN);
    for addr in to.split(',') {
        msg = msg.to(addr.trim().parse().map_err(|_| "bad recipient address")?);
    }
    let msg = msg.body(alert.body()).map_err(|e| e.to_string())?;

    let builder = match security {
        "tls" => AsyncSmtpTransport::<Tokio1Executor>::relay(host),
        "none" => Ok(AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(host)),
        _ => AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(host),
    }
    .map_err(|e| format!("SMTP: {e}"))?;
    let mut builder = builder.port(port).timeout(Some(Duration::from_secs(20)));
    if !username.is_empty() {
        builder = builder.credentials(Credentials::new(username.into(), password.into()));
    }
    builder
        .build()
        .send(msg)
        .await
        .map(|_| ())
        .map_err(|e| format!("SMTP: {e}"))
}

pub fn rfc3339(t: i64) -> String {
    time::OffsetDateTime::from_unix_timestamp(t)
        .ok()
        .and_then(|d| d.format(&time::format_description::well_known::Rfc3339).ok())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_are_masked_and_kept() {
        let stored = Channel::Telegram {
            bot_token: "123:abc".into(),
            chat_id: "42".into(),
        };
        let shown = stored.redacted();
        let Channel::Telegram { bot_token, .. } = &shown else {
            panic!()
        };
        assert_eq!(bot_token, MASK);

        let mut edited = shown.clone();
        if let Channel::Telegram { chat_id, .. } = &mut edited {
            *chat_id = "43".into();
        }
        edited.keep_secrets(Some(&stored));
        let Channel::Telegram { bot_token, chat_id } = edited else {
            panic!()
        };
        assert_eq!((bot_token.as_str(), chat_id.as_str()), ("123:abc", "43"));

        // A mask can't carry a secret over to a different kind of channel.
        let mut other = Channel::Gotify {
            server: "http://g".into(),
            token: MASK.into(),
        };
        other.keep_secrets(Some(&stored));
        let Channel::Gotify { token, .. } = other else { panic!() };
        assert_eq!(token, "");
    }

    #[test]
    fn empty_secrets_stay_empty() {
        let c = Channel::Ntfy {
            server: "https://ntfy.sh".into(),
            topic: "t".into(),
            token: String::new(),
            priority: 4,
        };
        let Channel::Ntfy { token, .. } = c.redacted() else {
            panic!()
        };
        assert_eq!(token, "");
    }

    #[test]
    fn validates_email() {
        let mut c = Channel::Email {
            host: "smtp.example.com".into(),
            port: 587,
            security: "starttls".into(),
            username: String::new(),
            password: String::new(),
            from: "Nexus <nexus@example.com>".into(),
            to: "me@example.com, you@example.com".into(),
        };
        assert!(c.validate().is_ok());
        if let Channel::Email { to, .. } = &mut c {
            *to = "nope".into();
        }
        assert!(c.validate().is_err());
    }
}
