//! Optional service runbooks. Instructions and links are inert data; Nexus never follows or runs them.

use super::{MAX_RECORDS, check_key, read, revision_valid, save};
use crate::{
    AppState,
    error::{AppError, AppResult},
    users::new_id,
};
use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path as FsPath, PathBuf},
};
use tokio::sync::Mutex;

const MAX_INSTRUCTIONS: usize = 1600;
const MAX_STEPS: usize = 10;
const MAX_STEP: usize = 220;
const MAX_LINKS: usize = 6;
const MAX_LINK_LABEL: usize = 80;
const MAX_URL: usize = 512;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct Link {
    label: String,
    url: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Runbook {
    revision: String,
    instructions: String,
    steps: Vec<String>,
    links: Vec<Link>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Update {
    revision: Option<String>,
    instructions: String,
    steps: Vec<String>,
    links: Vec<Link>,
}

type Records = BTreeMap<String, BTreeMap<String, Runbook>>;

pub(super) struct Runbooks {
    path: PathBuf,
    records: Mutex<Option<Records>>,
}

impl Runbooks {
    pub(super) fn load(data_dir: &FsPath) -> Self {
        // Keep the original passport file schema unchanged. Released builds using that file
        // can still open it after a rollback, and do not rewrite this independent file.
        let path = data_dir.join("service-runbooks.json");
        let records = match read(&path) {
            Ok(records) => Some(records),
            Err(_) => {
                tracing::warn!("service runbooks unavailable: unreadable local store");
                None
            }
        };
        Self {
            path,
            records: Mutex::new(records),
        }
    }
}

fn text_valid(s: &str, max: usize, multiline: bool) -> bool {
    s.len() <= max && !s.chars().any(|c| c.is_control() && !(multiline && c == '\n'))
}

fn link_valid(s: &str) -> bool {
    if s.len() > MAX_URL || s.chars().any(|c| c.is_whitespace() || c.is_control() || c == '\\') {
        return false;
    }
    let Some(rest) = s.strip_prefix("https://").or_else(|| s.strip_prefix("http://")) else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    reqwest::Url::parse(s).is_ok_and(|url| url.has_host() && url.username().is_empty() && url.password().is_none())
}

impl Update {
    fn validate(&self) -> AppResult<()> {
        if self.revision.as_deref().is_some_and(|s| !revision_valid(s))
            || !text_valid(&self.instructions, MAX_INSTRUCTIONS, true)
            || self.steps.len() > MAX_STEPS
            || self
                .steps
                .iter()
                .any(|s| s.trim().is_empty() || !text_valid(s, MAX_STEP, false))
            || self.links.len() > MAX_LINKS
            || self.links.iter().any(|l| {
                l.label.trim().is_empty() || !text_valid(&l.label, MAX_LINK_LABEL, false) || !link_valid(&l.url)
            })
        {
            return Err(AppError::bad_request("invalid service runbook"));
        }
        Ok(())
    }
}

fn loaded(store: &Option<Records>) -> AppResult<&Records> {
    store
        .as_ref()
        .ok_or_else(|| AppError::unavailable("service runbooks are unavailable"))
}

fn current<'a>(records: &'a Records, node: &str, id: &str) -> Option<&'a Runbook> {
    records.get(node).and_then(|entries| entries.get(id))
}

fn changed(records: &Records, node: &str, id: &str, body: Update) -> AppResult<Records> {
    body.validate()?;
    let previous = current(records, node, id);
    if body.revision.as_ref() != previous.map(|r| &r.revision) {
        return Err(AppError::new(StatusCode::CONFLICT, "service runbook changed"));
    }
    let instructions = body.instructions.trim().to_owned();
    let mut next = records.clone();
    if instructions.is_empty() && body.steps.is_empty() && body.links.is_empty() {
        if let Some(entries) = next.get_mut(node) {
            entries.remove(id);
            if entries.is_empty() {
                next.remove(node);
            }
        }
        return Ok(next);
    }
    if previous.is_none() && records.values().map(BTreeMap::len).sum::<usize>() >= MAX_RECORDS {
        return Err(AppError::bad_request("too many service runbooks"));
    }
    next.entry(node.into()).or_default().insert(
        id.into(),
        Runbook {
            revision: new_id(),
            instructions,
            steps: body.steps.into_iter().map(|s| s.trim().to_owned()).collect(),
            links: body
                .links
                .into_iter()
                .map(|l| Link {
                    label: l.label.trim().to_owned(),
                    url: l.url,
                })
                .collect(),
        },
    );
    Ok(next)
}

pub(super) async fn show(
    State(state): State<AppState>,
    Path((node, id)): Path<(String, String)>,
) -> AppResult<Json<Option<Runbook>>> {
    check_key(&state, &node, &id).await?;
    let records = state.service_passports.runbooks.records.lock().await;
    Ok(Json(current(loaded(&records)?, &node, &id).cloned()))
}

pub(super) async fn update(
    State(state): State<AppState>,
    Path((node, id)): Path<(String, String)>,
    Json(body): Json<Update>,
) -> AppResult<Json<Option<Runbook>>> {
    check_key(&state, &node, &id).await?;
    // Complete the private file and in-memory update together if the request disconnects.
    tokio::spawn(async move {
        let store = &state.service_passports.runbooks;
        let mut guard = store.records.lock().await;
        let next = changed(loaded(&guard)?, &node, &id, body)?;
        save(&store.path, &next).await?;
        let payload = current(&next, &node, &id).cloned();
        *guard = Some(next);
        Ok(Json(payload))
    })
    .await
    .map_err(|_| AppError::unavailable("service runbook could not be saved"))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{roles, users::Role};
    use axum::http::Method;

    #[test]
    fn only_allows_absolute_http_links_without_credentials() {
        for url in [
            "https://docs.example.test/ops?q=backup#restore",
            "http://nas.local:8080/help",
            "https://[::1]:8080/docs",
        ] {
            assert!(link_valid(url), "{url}");
        }
        for url in [
            "javascript:alert(1)",
            "data:text/html,test",
            "file:///etc/hosts",
            "//example.test",
            "https:example.test",
            "https:///example.test",
            "https://user:pass@example.test",
            "https://@example.test",
            "https://good.test\\@other.test",
            " https://example.test",
            "https://exa\nmple.test",
            "https://example.test/a b",
            "https://",
        ] {
            assert!(!link_valid(url), "{url:?}");
        }
        assert!(!link_valid(&format!("https://example.test/{}", "u".repeat(MAX_URL))));
    }

    fn request(revision: Option<String>, instructions: &str, steps: Vec<String>) -> Update {
        Update {
            revision,
            instructions: instructions.into(),
            steps,
            links: vec![],
        }
    }

    #[test]
    fn bounds_text_and_steps_and_rejects_empty_rows() {
        assert!(
            request(None, "line 1\nline 2", vec!["Check status".into()])
                .validate()
                .is_ok()
        );
        assert!(request(None, "\t", vec![]).validate().is_err());
        assert!(
            request(None, &"é".repeat(MAX_INSTRUCTIONS / 2 + 1), vec![])
                .validate()
                .is_err()
        );
        assert!(request(None, "", vec![" ".into()]).validate().is_err());
        assert!(
            request(None, "", vec!["check".into(); MAX_STEPS + 1])
                .validate()
                .is_err()
        );
        assert!(request(None, "", vec!["x".repeat(MAX_STEP + 1)]).validate().is_err());
        let mut body = request(None, "", vec![]);
        body.links = vec![
            Link {
                label: "Docs".into(),
                url: "https://example.test".into()
            };
            MAX_LINKS + 1
        ];
        assert!(body.validate().is_err());
    }

    #[test]
    fn create_edit_clear_revisions_and_service_scope() {
        let id = "compose:media:jellyfin";
        let records = changed(
            &Records::new(),
            "local",
            id,
            request(None, "  Check logs ", vec![" Inspect disk ".into()]),
        )
        .unwrap();
        let runbook = current(&records, "local", id).unwrap();
        assert_eq!(runbook.instructions, "Check logs");
        assert_eq!(runbook.steps, ["Inspect disk"]);
        assert!(current(&records, "other", id).is_none());
        assert!(matches!(
            changed(&records, "local", id, request(None, "stale", vec![])),
            Err(AppError(StatusCode::CONFLICT, _))
        ));
        let next = changed(
            &records,
            "local",
            id,
            request(Some(runbook.revision.clone()), "New", vec![]),
        )
        .unwrap();
        let newer = current(&next, "local", id).unwrap();
        assert_ne!(runbook.revision, newer.revision);
        let empty = changed(&next, "local", id, request(Some(newer.revision.clone()), "", vec![])).unwrap();
        assert!(empty.is_empty());
    }

    #[test]
    fn existing_viewer_and_operator_roles_apply() {
        let route = "/api/service-passports/local/compose:media:jellyfin/runbook";
        assert_eq!(roles::required(&Method::GET, route), Some(Role::Viewer));
        assert_eq!(roles::required(&Method::PUT, route), Some(Role::Operator));
    }
}
