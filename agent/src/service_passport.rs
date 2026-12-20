//! Optional operator documentation, stored on the hub; it never changes Docker or monitors.

use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
    path::{Path as FsPath, PathBuf},
};

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, State},
    http::StatusCode,
    routing::get,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use tokio::sync::Mutex;

use crate::{
    AppState,
    error::{AppError, AppResult},
    nodes::LOCAL,
    setup::write_private,
    users::new_id,
};

#[path = "service_runbook.rs"]
mod runbook;

const MAX_STORE: usize = 512 * 1024;
const MAX_RECORDS: usize = 256;
const MAX_LINKS: usize = 12;
const MAX_INCOMING: usize = 24;
const MAX_NOTE: usize = 800;

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Target {
    Service { node: String, id: String },
    Machine { id: String },
    Monitor { id: String },
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Passport {
    revision: String,
    note: String,
    depends_on: Vec<Target>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Update {
    revision: Option<String>,
    note: String,
    depends_on: Vec<Target>,
}

#[derive(Serialize)]
struct View {
    passport: Option<Passport>,
    used_by: Vec<Target>,
    more_used_by: bool,
}

type Records = BTreeMap<String, BTreeMap<String, Passport>>;

#[derive(Default)]
enum Store {
    #[default]
    Unreadable,
    Loaded(Records),
}

pub struct Passports {
    path: PathBuf,
    records: Mutex<Store>,
    runbooks: runbook::Runbooks,
}

impl Passports {
    pub fn load(data_dir: &FsPath) -> Self {
        let path = data_dir.join("service-passports.json");
        let records = match read(&path) {
            Ok(records) => Store::Loaded(records),
            Err(_) => {
                tracing::warn!("service passports unavailable: unreadable local store");
                Store::Unreadable
            }
        };
        Self {
            path,
            records: Mutex::new(records),
            runbooks: runbook::Runbooks::load(data_dir),
        }
    }

    /// Optional incident view: return only explicit machine dependencies for the requested
    /// active service identities. Excludes notes and service/monitor links.
    pub(crate) async fn machine_dependencies(
        &self,
        services: &BTreeSet<(&str, &str)>,
    ) -> BTreeMap<(String, String), Vec<String>> {
        let store = self.records.lock().await;
        let Ok(records) = loaded(&store) else {
            return BTreeMap::new();
        };
        services
            .iter()
            .filter_map(|&(node, service)| {
                let item = records.get(node)?.get(service)?;
                let machines = item
                    .depends_on
                    .iter()
                    .filter_map(|target| match target {
                        Target::Machine { id } => Some(id.clone()),
                        _ => None,
                    })
                    .collect::<Vec<_>>();
                (!machines.is_empty()).then(|| ((node.to_owned(), service.to_owned()), machines))
            })
            .collect()
    }
}

async fn save(path: &FsPath, next: &impl Serialize) -> AppResult<()> {
    let data = serde_json::to_vec(next).map_err(anyhow::Error::from)?;
    if data.len() > MAX_STORE {
        return Err(AppError::bad_request("service documentation store is full"));
    }
    let path = path.to_owned();
    let write = tokio::task::spawn_blocking(move || write_private(&path, &data));
    if !matches!(write.await, Ok(Ok(()))) {
        return Err(AppError::unavailable("service documentation could not be saved"));
    }
    Ok(())
}

fn read<T: DeserializeOwned + Default>(path: &FsPath) -> anyhow::Result<T> {
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(T::default()),
        Err(e) => return Err(e.into()),
    };
    let mut buffer = Vec::new();
    file.take((MAX_STORE + 1) as u64).read_to_end(&mut buffer)?;
    anyhow::ensure!(buffer.len() <= MAX_STORE, "service documentation store is too large");
    Ok(serde_json::from_slice(&buffer)?)
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/service-passports/{node}/{id}", get(show).put(update))
        .route(
            "/api/service-passports/{node}/{id}/runbook",
            get(runbook::show).put(runbook::update),
        )
        .layer(DefaultBodyLimit::max(16 * 1024))
}

fn safe_id(s: &str) -> bool {
    s.len() <= 80
        && s.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.'))
}

fn service_id(s: &str) -> bool {
    match s.split(':').collect::<Vec<_>>().as_slice() {
        ["compose", project, service] => safe_id(project) && safe_id(service),
        ["container", digest] => digest.len() == 64 && digest.bytes().all(|c| c.is_ascii_hexdigit()),
        _ => false,
    }
}

pub(crate) fn docker_service_id(project: Option<&str>, service: Option<&str>, id: &str) -> Option<String> {
    if let (Some(project), Some(service)) = (project, service)
        && safe_id(project)
        && safe_id(service)
    {
        return Some(format!("compose:{project}:{service}"));
    }
    (id.len() == 64 && id.bytes().all(|c| c.is_ascii_hexdigit())).then(|| format!("container:{id}"))
}

fn target_valid(target: &Target) -> bool {
    match target {
        Target::Service { node, id } => safe_id(node) && service_id(id),
        Target::Machine { id } | Target::Monitor { id } => safe_id(id),
    }
}

fn revision_valid(s: &str) -> bool {
    s.len() == 16 && s.bytes().all(|c| c.is_ascii_hexdigit())
}

impl Update {
    fn validate(&self, here: &Target) -> AppResult<()> {
        if self.revision.as_deref().is_some_and(|s| !revision_valid(s))
            || self.note.len() > MAX_NOTE
            || self.note.chars().any(|c| c.is_control() && c != '\n')
            || self.depends_on.len() > MAX_LINKS
            || self
                .depends_on
                .iter()
                .any(|target| target == here || !target_valid(target))
            || self.depends_on.iter().collect::<BTreeSet<_>>().len() != self.depends_on.len()
        {
            return Err(AppError::bad_request("invalid passport note or dependency list"));
        }
        Ok(())
    }
}

async fn check_key(state: &AppState, node: &str, id: &str) -> AppResult<()> {
    if !safe_id(node) || !service_id(id) {
        return Err(AppError::bad_request("invalid service passport identifier"));
    }
    if node != LOCAL && state.registry.get(node).await.is_none() {
        return Err(AppError::not_found("unknown machine"));
    }
    Ok(())
}

fn loaded(store: &Store) -> AppResult<&Records> {
    match store {
        Store::Loaded(records) => Ok(records),
        Store::Unreadable => Err(AppError::unavailable("service passports are unavailable")),
    }
}

fn view(records: &Records, node: &str, id: &str) -> View {
    let target = Target::Service {
        node: node.into(),
        id: id.into(),
    };
    let mut incoming = records
        .iter()
        .flat_map(|(n, items)| {
            items
                .iter()
                .filter(|(_, item)| item.depends_on.contains(&target))
                .map(|(i, _)| Target::Service {
                    node: n.clone(),
                    id: i.clone(),
                })
        })
        .take(MAX_INCOMING + 1)
        .collect::<Vec<_>>();
    let more_used_by = incoming.len() > MAX_INCOMING;
    incoming.truncate(MAX_INCOMING);
    View {
        passport: records.get(node).and_then(|r| r.get(id)).cloned(),
        used_by: incoming,
        more_used_by,
    }
}

async fn show(State(state): State<AppState>, Path((node, id)): Path<(String, String)>) -> AppResult<Json<View>> {
    check_key(&state, &node, &id).await?;
    let records = state.service_passports.records.lock().await;
    Ok(Json(view(loaded(&records)?, &node, &id)))
}

fn changed(records: &Records, node: &str, id: &str, body: Update) -> AppResult<Records> {
    let current = records.get(node).and_then(|r| r.get(id));
    if body.revision.as_ref() != current.map(|p| &p.revision) {
        return Err(AppError::new(StatusCode::CONFLICT, "service passport changed"));
    }
    let note = body.note.trim().to_owned();
    let mut next = records.clone();
    if note.is_empty() && body.depends_on.is_empty() {
        if let Some(entries) = next.get_mut(node) {
            entries.remove(id);
            if entries.is_empty() {
                next.remove(node);
            }
        }
        return Ok(next);
    }
    if current.is_none() && records.values().map(BTreeMap::len).sum::<usize>() >= MAX_RECORDS {
        return Err(AppError::bad_request("too many service passports"));
    }
    next.entry(node.into()).or_default().insert(
        id.into(),
        Passport {
            revision: new_id(),
            note,
            depends_on: body.depends_on,
        },
    );
    Ok(next)
}

async fn update(
    State(state): State<AppState>,
    Path((node, id)): Path<(String, String)>,
    Json(body): Json<Update>,
) -> AppResult<Json<View>> {
    check_key(&state, &node, &id).await?;
    body.validate(&Target::Service {
        node: node.clone(),
        id: id.clone(),
    })?;
    // Keep the lock and the in-memory commit together even if the client disconnects.
    tokio::spawn(async move {
        let store = &state.service_passports;
        let mut guard = store.records.lock().await;
        let next = changed(loaded(&guard)?, &node, &id, body)?;
        save(&store.path, &next).await?;
        let payload = view(&next, &node, &id);
        *guard = Store::Loaded(next);
        Ok(Json(payload))
    })
    .await
    .map_err(|_| AppError::unavailable("service passports could not be saved"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn service(node: &str, id: &str) -> Target {
        Target::Service {
            node: node.into(),
            id: id.into(),
        }
    }

    #[test]
    fn rejects_self_duplicates_paths_and_control_characters() {
        let here = service("local", "compose:media:api");
        let other = service("local", "compose:media:db");
        let update = |note: &str, links: Vec<Target>| Update {
            revision: None,
            note: note.into(),
            depends_on: links,
        };
        assert!(
            update("Check the mount\nthen start", vec![other.clone()])
                .validate(&here)
                .is_ok()
        );
        assert!(update("x", vec![other.clone(), other]).validate(&here).is_err());
        assert!(update("x", vec![here.clone()]).validate(&here).is_err());
        assert!(update("\t", vec![]).validate(&here).is_err());
        assert!(
            update("x", vec![service("local", "compose:../ssh:api")])
                .validate(&here)
                .is_err()
        );
        assert!(
            update(
                "x",
                vec![Target::Monitor {
                    id: "https://example.test".into()
                }]
            )
            .validate(&here)
            .is_err()
        );
        assert!(update(&"a".repeat(801), vec![]).validate(&here).is_err());
    }

    #[test]
    fn incoming_links_are_direct_and_stale_edits_conflict() {
        let a = "compose:media:app";
        let b = "compose:media:db";
        let c = "compose:media:worker";
        let request = |note: &str, depends_on: Vec<Target>, revision: Option<String>| Update {
            note: note.into(),
            depends_on,
            revision,
        };
        let records = changed(
            &Records::new(),
            "local",
            a,
            request("note", vec![service("nas", b)], None),
        )
        .unwrap();
        let records = changed(&records, "local", c, request("", vec![service("local", a)], None)).unwrap();
        assert_eq!(view(&records, "nas", b).used_by, vec![service("local", a)]);
        assert_eq!(view(&records, "local", a).used_by, vec![service("local", c)]);
        assert_eq!(view(&records, "local", b).used_by, vec![]);
        assert!(matches!(
            changed(&records, "local", a, request("new", vec![], None)),
            Err(AppError(StatusCode::CONFLICT, _))
        ));
        let rev = view(&records, "local", a).passport.map(|p| p.revision);
        let deleted = changed(&records, "local", a, request("", vec![], rev)).unwrap();
        assert!(view(&deleted, "nas", b).used_by.is_empty());
        assert!(view(&deleted, "local", a).passport.is_none());
    }
}
