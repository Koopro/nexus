//! Who did what, when: sign-ins, account changes and every change made through the API.
//! Kept in `data_dir/audit.jsonl`, one JSON object per line; the newest entries also in memory.

use std::{
    collections::VecDeque,
    io::{BufRead, Write},
    path::{Path, PathBuf},
    sync::Mutex,
};

use axum::{
    Json,
    extract::{Query, Request, State},
    http::Method,
    middleware::Next,
    response::Response,
};
use axum_extra::extract::cookie::CookieJar;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::{AppState, auth, security, users::now};

/// Entries kept in memory and in the file after it is trimmed.
const KEEP: usize = 5000;
/// The file is rewritten with the newest KEEP entries once it has this many more.
const TRIM_AFTER: usize = 2 * KEEP;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    pub ts: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ip: Option<String>,
    /// `login`, `user.create`, `api` and so on.
    pub action: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// HTTP status for `api` entries; false for failed sign-ins and the like.
    #[serde(default = "yes")]
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<u16>,
}

fn yes() -> bool {
    true
}

pub struct Audit {
    recent: Mutex<VecDeque<Entry>>,
    tx: Option<mpsc::UnboundedSender<Entry>>,
}

impl Audit {
    /// Loads the newest entries and starts the writer. Needs a Tokio runtime.
    pub fn start(data_dir: &Path) -> Self {
        let path = data_dir.join("audit.jsonl");
        let recent = read_tail(&path);
        let lines = recent.len();
        let (tx, rx) = mpsc::unbounded_channel();
        tokio::spawn(writer(path, rx, lines));
        Self {
            recent: Mutex::new(recent),
            tx: Some(tx),
        }
    }

    /// For tests: memory only.
    #[cfg(test)]
    pub fn memory() -> Self {
        Self {
            recent: Default::default(),
            tx: None,
        }
    }

    pub fn record(&self, e: Entry) {
        {
            let mut r = self.recent.lock().unwrap();
            if r.len() >= KEEP {
                r.pop_front();
            }
            r.push_back(e.clone());
        }
        if let Some(tx) = &self.tx {
            let _ = tx.send(e);
        }
    }

    /// Shorthand for account events.
    pub fn event(
        &self,
        user: Option<&str>,
        ip: Option<std::net::IpAddr>,
        action: &str,
        target: Option<&str>,
        ok: bool,
    ) {
        self.record(Entry {
            ts: now(),
            user: user.map(str::to_owned),
            ip: ip.map(|i| i.to_string()),
            action: action.into(),
            target: target.map(str::to_owned),
            ok,
            status: None,
        });
    }

    /// Newest first, older than `before` (unix seconds) if given.
    pub fn page(&self, limit: usize, before: Option<u64>, user: Option<&str>) -> Vec<Entry> {
        let r = self.recent.lock().unwrap();
        r.iter()
            .rev()
            .filter(|e| before.is_none_or(|b| e.ts < b))
            .filter(|e| user.is_none_or(|u| e.user.as_deref() == Some(u)))
            .take(limit)
            .cloned()
            .collect()
    }
}

fn read_tail(path: &Path) -> VecDeque<Entry> {
    let mut out = VecDeque::new();
    let Ok(f) = std::fs::File::open(path) else { return out };
    for line in std::io::BufReader::new(f).lines().map_while(Result::ok) {
        if let Ok(e) = serde_json::from_str::<Entry>(&line) {
            if out.len() >= KEEP {
                out.pop_front();
            }
            out.push_back(e);
        }
    }
    out
}

async fn writer(path: PathBuf, mut rx: mpsc::UnboundedReceiver<Entry>, mut lines: usize) {
    while let Some(first) = rx.recv().await {
        let mut batch = vec![first];
        while let Ok(e) = rx.try_recv() {
            batch.push(e);
        }
        lines += batch.len();
        let trim = lines > TRIM_AFTER;
        let p = path.clone();
        let res = tokio::task::spawn_blocking(move || -> std::io::Result<()> {
            if trim {
                let mut all: Vec<Entry> = read_tail(&p).into();
                all.extend(batch);
                let start = all.len().saturating_sub(KEEP);
                let mut buf = Vec::new();
                for e in &all[start..] {
                    serde_json::to_writer(&mut buf, e)?;
                    buf.push(b'\n');
                }
                crate::setup::write_private(&p, &buf).map_err(std::io::Error::other)?;
                return Ok(());
            }
            let mut opts = std::fs::OpenOptions::new();
            opts.create(true).append(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600);
            }
            let mut f = opts.open(&p)?;
            let mut buf = Vec::new();
            for e in &batch {
                serde_json::to_writer(&mut buf, e)?;
                buf.push(b'\n');
            }
            f.write_all(&buf)
        })
        .await;
        if trim {
            lines = KEEP;
        }
        if !matches!(res, Ok(Ok(()))) {
            tracing::warn!("could not write the audit log: {res:?}");
        }
    }
}

/// Paths whose changes are recorded as named events by their handlers instead.
fn recorded_elsewhere(path: &str) -> bool {
    path.starts_with("/api/auth/")
        || path.starts_with("/api/account")
        || path.starts_with("/api/users")
        || path.starts_with("/api/keys")
        || path == "/api/setup/password"
        // The dashboard's status lights; a read, however it is sent.
        || path == "/api/dashboard/ping"
        || path == "/api/monitors/test"
        || path == "/api/notifiers/test"
        || path == "/api/ups/test"
        // Job reports are frequent and authorize a scoped credential, not an operator action.
        || path.starts_with("/api/cron-checkin/")
}

/// Opening a terminal is a GET (a WebSocket) but worth recording.
pub fn is_terminal(path: &str) -> bool {
    let p = crate::roles::agent_path(path);
    p.as_deref()
        .is_some_and(|p| p == "/api/v1/shell" || (p.starts_with("/api/v1/containers/") && p.ends_with("/exec")))
}

/// Outer middleware: records every change made with a panel session.
pub async fn record_changes(State(state): State<AppState>, jar: CookieJar, req: Request, next: Next) -> Response {
    let path = req.uri().path().to_owned();
    let method = req.method().clone();
    let interesting = path.starts_with("/api/")
        && !recorded_elsewhere(&path)
        && (!matches!(method, Method::GET | Method::HEAD | Method::OPTIONS) || is_terminal(&path));
    if !interesting {
        return next.run(req).await;
    }
    // Calls with the machine token come from a hub, which records them itself.
    let user = match auth::principal(&state, req.headers(), &jar) {
        None | Some(auth::Principal::Token) => None,
        Some(who) => Some(crate::accounts::actor(&who)),
    };
    let ip = security::client_ip(&req);
    let res = next.run(req).await;
    // Without a session or key the request was refused before doing anything.
    if let Some(user) = user {
        let status = res.status();
        state.audit.record(Entry {
            ts: now(),
            user: Some(user),
            ip: ip.map(|i| i.to_string()),
            action: if is_terminal(&path) {
                "terminal".into()
            } else {
                "api".into()
            },
            target: Some(format!("{method} {path}")),
            ok: status.is_success() || status.is_redirection() || status.as_u16() == 101,
            status: Some(status.as_u16()),
        });
    }
    res
}

#[derive(Deserialize)]
pub struct PageQuery {
    limit: Option<usize>,
    before: Option<u64>,
    user: Option<String>,
}

/// `GET /api/audit`: admins only (see roles.rs).
pub async fn list(State(state): State<AppState>, Query(q): Query<PageQuery>) -> Json<Value> {
    let limit = q.limit.unwrap_or(100).clamp(1, 500);
    let entries = state.audit.page(limit, q.before, q.user.as_deref());
    Json(json!({ "entries": entries }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paging_newest_first() {
        let a = Audit::memory();
        for i in 0..5 {
            a.record(Entry {
                ts: 100 + i,
                user: Some(if i % 2 == 0 { "anna" } else { "ben" }.into()),
                ip: None,
                action: "api".into(),
                target: None,
                ok: true,
                status: None,
            });
        }
        let p = a.page(2, None, None);
        assert_eq!(p.iter().map(|e| e.ts).collect::<Vec<_>>(), vec![104, 103]);
        let p = a.page(10, Some(103), None);
        assert_eq!(p[0].ts, 102);
        let p = a.page(10, None, Some("ben"));
        assert_eq!(p.len(), 2);
    }

    #[test]
    fn what_gets_recorded() {
        assert!(is_terminal("/api/nodes/pi/shell"));
        assert!(is_terminal("/api/v1/containers/abc/exec"));
        assert!(!is_terminal("/api/v1/containers/abc/logs"));
        assert!(recorded_elsewhere("/api/auth/login"));
        assert!(!recorded_elsewhere("/api/nodes"));
    }
}
