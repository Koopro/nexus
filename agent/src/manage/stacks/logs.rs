//! Stack log selections are verified on the requested Docker node, without an inspect or
//! fallback by name. An immutable full container ID cannot silently select a replacement.

use std::time::Duration;

use axum::{
    extract::{Path, State, ws::WebSocketUpgrade},
    response::Response,
};
use bollard::{models::ContainerSummary, query_parameters::ListContainersOptions};
use tokio::sync::{Semaphore, SemaphorePermit};

use super::{checked_name, docker, valid_stack_name};
use crate::{
    AppState,
    error::{AppError, AppResult},
};

const MAX_STACK_LOG_STREAMS: usize = 16;
static STACK_LOG_SLOTS: Semaphore = Semaphore::const_new(MAX_STACK_LOG_STREAMS);

fn stack_log_slot() -> AppResult<SemaphorePermit<'static>> {
    STACK_LOG_SLOTS.try_acquire().map_err(|_| {
        AppError::new(
            axum::http::StatusCode::TOO_MANY_REQUESTS,
            "Stack log stream capacity reached",
        )
    })
}

fn full_id(id: &str) -> bool {
    id.len() == 64 && id.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

fn belongs(row: &ContainerSummary, project: &str, id: &str) -> bool {
    row.id.as_deref() == Some(id)
        && row.state.is_some_and(|s| s.to_string() == "running")
        && row.labels.as_ref().is_some_and(|labels| {
            labels.get("com.docker.compose.project").is_some_and(|p| p == project)
                && labels
                    .get("com.docker.compose.service")
                    .is_some_and(|s| valid_stack_name(s))
                && labels
                    .get("com.docker.compose.oneoff")
                    .is_some_and(|s| s.eq_ignore_ascii_case("false"))
        })
}

pub async fn stack_container_logs(
    State(state): State<AppState>,
    Path((project, id)): Path<(String, String)>,
    ws: WebSocketUpgrade,
) -> AppResult<Response> {
    checked_name(&project)?;
    if !full_id(&id) {
        return Err(AppError::bad_request("A full container ID is required"));
    }
    let d = docker(&state)?.clone();
    let slot = stack_log_slot()?;
    let opts = ListContainersOptions {
        all: false,
        limit: Some(2),
        filters: Some(
            [
                ("id".into(), vec![id.clone()]),
                ("label".into(), vec![format!("com.docker.compose.project={project}")]),
            ]
            .into(),
        ),
        ..Default::default()
    };
    let rows = tokio::time::timeout(Duration::from_secs(3), d.list_containers(Some(opts)))
        .await
        .ok()
        .and_then(Result::ok)
        .ok_or_else(|| AppError::unavailable("Docker inventory is unavailable"))?;
    if rows.len() != 1 || !belongs(&rows[0], &project, &id) {
        return Err(AppError::not_found("No matching running container in this stack"));
    }
    Ok(crate::docker::stream_logs(
        d,
        id,
        100,
        true,
        ws.max_message_size(1024).max_frame_size(1024),
        Some(slot),
    ))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn row(id: &str, project: &str, oneoff: &str, state: &str) -> ContainerSummary {
        serde_json::from_value(json!({
            "Id": id, "State": state,
            "Labels": {
                "com.docker.compose.project": project,
                "com.docker.compose.service": "jellyfin",
                "com.docker.compose.oneoff": oneoff,
            }
        }))
        .unwrap()
    }

    #[test]
    fn stack_stream_slots_are_nonblocking_and_reusable() {
        let mut slots: Vec<_> = (0..MAX_STACK_LOG_STREAMS).map(|_| stack_log_slot().unwrap()).collect();
        assert_eq!(
            stack_log_slot().unwrap_err().0,
            axum::http::StatusCode::TOO_MANY_REQUESTS,
        );
        slots.pop();
        assert!(stack_log_slot().is_ok());
    }

    #[test]
    fn only_a_full_exact_scoped_running_instance() {
        let id = "a".repeat(64);
        assert!(full_id(&id));
        assert!(!full_id(&id[..12]));
        assert!(!full_id(&id.to_uppercase()));
        assert!(belongs(&row(&id, "media", "False", "running"), "media", &id));
        assert!(!belongs(&row(&id, "media-other", "False", "running"), "media", &id));
        assert!(!belongs(&row(&id, "media", "True", "running"), "media", &id));
        assert!(!belongs(&row(&id, "media", "False", "exited"), "media", &id));
        assert!(!belongs(
            &row(&"b".repeat(64), "media", "False", "running"),
            "media",
            &id
        ));
    }
}
