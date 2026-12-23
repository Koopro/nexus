//! systemd services of this machine: which ones run, which failed, and a restart. Off unless
//! `features.services = true`.

use std::time::Duration;

use axum::{
    Json,
    extract::{Path, State},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::process::Command;

use crate::{
    AppState,
    error::{AppError, AppResult},
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Service {
    /// Without the `.service` at the end.
    pub name: String,
    /// "active", "inactive", "failed", "activating", ...
    pub active: String,
    /// "running", "exited", "dead", ...
    pub sub: String,
    pub description: String,
}

async fn systemctl(args: &[&str], secs: u64) -> Result<String, String> {
    let mut c = Command::new("systemctl");
    c.args(args).env("LC_ALL", "C").kill_on_drop(true);
    let out = tokio::time::timeout(Duration::from_secs(secs), c.output())
        .await
        .map_err(|_| format!("systemctl did not finish within {secs} seconds"))?
        .map_err(|_| "this machine has no systemd".to_owned())?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(err.trim().chars().take(400).collect());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Reads `systemctl list-units --type=service --all --plain --no-legend`.
fn parse(text: &str) -> Vec<Service> {
    text.lines()
        .filter_map(|l| {
            let mut w = l.split_whitespace();
            let name = w.next()?.strip_suffix(".service")?.to_owned();
            // Only mentioned by another unit, not installed.
            if w.next()? == "not-found" {
                return None;
            }
            Some(Service {
                name,
                active: w.next()?.into(),
                sub: w.next()?.into(),
                description: w.collect::<Vec<_>>().join(" "),
            })
        })
        .collect()
}

pub async fn read(state: &AppState) -> AppResult<Vec<Service>> {
    if !state.cfg.features.services {
        return Err(AppError::forbidden(
            "Services are off on this machine. Set features.services = true to show them.",
        ));
    }
    let args = [
        "list-units",
        "--type=service",
        "--all",
        "--plain",
        "--no-legend",
        "--no-pager",
        "--full",
    ];
    systemctl(&args, 20)
        .await
        .map(|t| parse(&t))
        .map_err(AppError::unavailable)
}

/// Services whose restart ends sessions, Nexus itself or the whole system.
fn locked(name: &str) -> bool {
    // Escaped names (`\x2d`) can't be forwarded to another machine.
    name.contains('\\')
        || matches!(name, "nexus" | "dbus" | "dbus-broker")
        || ["systemd-", "user@", "user-runtime-dir@", "getty@"]
            .iter()
            .any(|p| name.starts_with(p))
}

/// `GET /api/v1/services`
pub async fn list(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let all: Vec<Value> = read(&state)
        .await?
        .into_iter()
        .map(|s| {
            let locked = locked(&s.name);
            let mut v = json!(s);
            v["locked"] = json!(locked);
            v
        })
        .collect();
    Ok(Json(json!(all)))
}

/// `POST /api/v1/services/{name}/restart`: only for services the list shows.
pub async fn restart(State(state): State<AppState>, Path(name): Path<String>) -> AppResult<Json<Value>> {
    if !read(&state).await?.iter().any(|s| s.name == name) {
        return Err(AppError::not_found("no such service"));
    }
    if locked(&name) {
        return Err(AppError::bad_request("Nexus does not restart this service."));
    }
    tracing::warn!(service = %name, "restart requested");
    systemctl(&["restart", "--", &format!("{name}.service")], 90)
        .await
        .map_err(|e| AppError::new(axum::http::StatusCode::BAD_GATEWAY, e))?;
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_unit_list() {
        let s = parse(
            "cron.service loaded active running Regular background program processing daemon\n\
             nginx.service loaded failed failed A web server\n\
             plymouth.service not-found inactive dead plymouth.service\n\
             user@1000.service loaded active running User Manager for UID 1000\n\
             odd line\n",
        );
        assert_eq!(s.len(), 3);
        assert_eq!((s[1].name.as_str(), s[1].active.as_str()), ("nginx", "failed"));
        assert_eq!(s[0].description, "Regular background program processing daemon");
        assert!(locked(&s[2].name) && !locked("cron") && locked("nexus"));
    }
}
