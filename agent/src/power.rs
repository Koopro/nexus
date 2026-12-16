//! Reboot and shutdown, off unless `features.power = true`.

use axum::{
    Json,
    extract::{Path, State},
};
use serde_json::{Value, json};

use crate::{
    AppState,
    error::{AppError, AppResult},
};

pub async fn power(State(state): State<AppState>, Path(action): Path<String>) -> AppResult<Json<Value>> {
    if !state.cfg.features.power {
        return Err(AppError::forbidden(
            "Power control is disabled on this node. Set features.power = true to allow it.",
        ));
    }
    let args: &[&str] = match action.as_str() {
        "reboot" => &["reboot"],
        "shutdown" => &["poweroff"],
        other => return Err(AppError::bad_request(format!("unknown power action '{other}'"))),
    };
    tracing::warn!(%action, "power action requested");
    let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    // Reply first, then act, so the panel gets a response.
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        match tokio::process::Command::new("systemctl").args(&args).status().await {
            Ok(s) if s.success() => {}
            Ok(s) => tracing::error!("systemctl {args:?} exited with {s}"),
            Err(e) => tracing::error!("systemctl {args:?} failed: {e}"),
        }
    });
    Ok(Json(json!({ "ok": true, "action": action })))
}
