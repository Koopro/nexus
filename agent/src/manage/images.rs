//! Images: list, pull, remove, prune, and checking registries for newer versions.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use axum::{
    Json,
    extract::{Path, Query, State},
};
use bollard::{
    Docker,
    query_parameters::{
        CreateImageOptions, ListContainersOptions, ListImagesOptions, PruneImagesOptions, RemoveImageOptions,
    },
};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::Mutex;

use super::{JobLog, docker, jobs, manage};
use crate::{
    AppState,
    error::{AppError, AppResult},
};

#[derive(Serialize)]
struct ImageRow {
    id: String,
    tags: Vec<String>,
    size: i64,
    created: i64,
    /// Containers (running or not) made from this image.
    containers: Vec<String>,
    dangling: bool,
}

pub async fn list(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let d = docker(&state)?;
    let (images, containers) = tokio::try_join!(
        d.list_images(Some(ListImagesOptions::default())),
        d.list_containers(Some(ListContainersOptions {
            all: true,
            ..Default::default()
        })),
    )?;
    let mut users: HashMap<String, Vec<String>> = HashMap::new();
    for c in containers {
        if let Some(img) = c.image_id {
            let name = c
                .names
                .and_then(|n| n.into_iter().next())
                .map(|n| n.trim_start_matches('/').to_string())
                .unwrap_or_default();
            users.entry(img).or_default().push(name);
        }
    }
    let mut rows: Vec<ImageRow> = images
        .into_iter()
        .map(|i| {
            let tags: Vec<String> = i.repo_tags.into_iter().filter(|t| t != "<none>:<none>").collect();
            let mut containers = users.remove(&i.id).unwrap_or_default();
            containers.sort();
            ImageRow {
                dangling: tags.is_empty(),
                id: i.id,
                tags,
                size: i.size,
                created: i.created,
                containers,
            }
        })
        .collect();
    rows.sort_by(|a, b| a.tags.first().cmp(&b.tags.first()).then(b.created.cmp(&a.created)));
    Ok(Json(json!(rows)))
}

/// Adds `:latest` to a reference without tag or digest, like `docker pull` does.
pub fn with_tag(image: &str) -> String {
    let last = image.rsplit('/').next().unwrap_or(image);
    if image.contains('@') || last.contains(':') {
        image.to_string()
    } else {
        format!("{image}:latest")
    }
}

pub fn valid_reference(image: &str) -> bool {
    !image.is_empty()
        && image.len() <= 512
        && !image.starts_with('-')
        && image
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/' | ':' | '@'))
}

/// Pulls an image, writing Docker's progress to the job log without the per-chunk noise.
pub async fn pull_image(state: &AppState, d: &Docker, image: &str, log: &JobLog) -> anyhow::Result<()> {
    let image = with_tag(image);
    log.line(format!("Pulling {image}"));
    let creds = state.manage.registries.creds_for_image(&image).await;
    let (from_image, tag) = match image.split_once('@') {
        Some(_) => (image.clone(), None),
        None => {
            let (repo, tag) = image.rsplit_once(':').unwrap_or((&image, "latest"));
            (repo.to_string(), Some(tag.to_string()))
        }
    };
    let mut stream = d.create_image(
        Some(CreateImageOptions {
            from_image: Some(from_image),
            tag,
            ..Default::default()
        }),
        None,
        creds,
    );
    let mut last: HashMap<String, String> = HashMap::new();
    while let Some(item) = stream.next().await {
        let info = item.map_err(|e| anyhow::anyhow!("{}", crate::error::AppError::from(e).1))?;
        if let Some(err) = info.error_detail.and_then(|e| e.message) {
            anyhow::bail!(err);
        }
        let Some(status) = info.status else { continue };
        // "Downloading" and "Extracting" repeat for every chunk; show each layer's step once.
        let key = info.id.clone().unwrap_or_default();
        if last.get(&key) == Some(&status) {
            continue;
        }
        last.insert(key, status.clone());
        match info.id {
            Some(id) if !status.starts_with("Digest") && !status.starts_with("Status") => {
                log.line(format!("  {id}: {status}"))
            }
            _ => log.line(status),
        }
    }
    Ok(())
}

#[derive(Deserialize)]
pub struct PullInput {
    image: String,
}

pub async fn pull(State(state): State<AppState>, Json(input): Json<PullInput>) -> AppResult<Json<Value>> {
    let d = manage(&state)?.clone();
    let image = input.image.trim().to_string();
    if !valid_reference(&image) {
        return Err(AppError::bad_request(
            "That doesn't look like an image name, e.g. nginx:latest",
        ));
    }
    let st = state.clone();
    let id = state
        .manage
        .jobs
        .spawn("pull", format!("Pull {image}"), image.clone(), move |log| async move {
            pull_image(&st, &d, &image, &log).await?;
            st.manage.updates.forget(&with_tag(&image)).await;
            Ok(None)
        });
    Ok(jobs::started(id))
}

#[derive(Deserialize)]
pub struct RemoveQuery {
    force: Option<bool>,
}

pub async fn remove(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<RemoveQuery>,
) -> AppResult<Json<Value>> {
    let d = manage(&state)?;
    let res = d
        .remove_image(
            &id,
            Some(RemoveImageOptions {
                force: q.force.unwrap_or(false),
                ..Default::default()
            }),
            None,
        )
        .await?;
    Ok(Json(json!({ "removed": res.len() })))
}

#[derive(Deserialize, Default)]
pub struct PruneInput {
    /// Also remove tagged images no container uses, not just dangling ones.
    #[serde(default)]
    all: bool,
}

pub async fn prune(State(state): State<AppState>, body: Option<Json<PruneInput>>) -> AppResult<Json<Value>> {
    let d = manage(&state)?;
    let all = body.map(|b| b.0.all).unwrap_or(false);
    let mut filters = HashMap::new();
    filters.insert(
        "dangling".to_string(),
        vec![if all { "false" } else { "true" }.to_string()],
    );
    let res = d
        .prune_images(Some(PruneImagesOptions { filters: Some(filters) }))
        .await?;
    Ok(Json(json!({
        "removed": res.images_deleted.map(|v| v.len()).unwrap_or(0),
        "reclaimed": res.space_reclaimed.unwrap_or(0),
    })))
}

// ---------------------------------------------------------------------------------------------
// Update checks

/// How long a registry answer is trusted. Docker Hub limits anonymous lookups.
const UPDATE_TTL: Duration = Duration::from_secs(3 * 3600);

#[derive(Clone, Serialize)]
pub struct UpdateStatus {
    pub image: String,
    /// `true` when the registry has a different digest than any the local image was pulled as.
    pub update: bool,
    /// The image was built locally or the registry would not say.
    pub error: Option<String>,
    pub checked: u64,
    /// Containers on this image.
    pub containers: Vec<String>,
    /// What the registry has now, so an update that failed isn't tried again for the same one.
    #[serde(skip)]
    pub digest: String,
}

#[derive(Default)]
pub struct UpdateCache {
    map: Mutex<BTreeMap<String, (Instant, UpdateStatus)>>,
    checking: Mutex<()>,
}

impl UpdateCache {
    pub async fn forget(&self, image: &str) {
        self.map.lock().await.remove(image);
    }
}

pub async fn updates(State(state): State<AppState>) -> AppResult<Json<Value>> {
    docker(&state)?;
    let map = state.manage.updates.map.lock().await;
    let list: Vec<&UpdateStatus> = map
        .values()
        .filter(|(at, _)| at.elapsed() < UPDATE_TTL)
        .map(|(_, s)| s)
        .collect();
    Ok(Json(json!(list)))
}

#[derive(Deserialize, Default)]
pub struct CheckInput {
    /// Ask the registries again even for images checked recently.
    #[serde(default)]
    force: bool,
}

/// Asks the registries for the current digest of every image a container uses. Runs as a
/// job because a dozen lookups can take longer than the hub waits for an answer.
pub async fn check_updates(State(state): State<AppState>, body: Option<Json<CheckInput>>) -> AppResult<Json<Value>> {
    let d = docker(&state)?.clone();
    let force = body.map(|b| b.0.force).unwrap_or(false);
    if let Some(id) = state.manage.jobs.running_for("image-updates") {
        return Ok(jobs::started(id));
    }
    let st = state.clone();
    let id = state.manage.jobs.spawn(
        "check-updates",
        "Check for image updates",
        "image-updates",
        move |log| async move {
            let _one = st.manage.updates.checking.lock().await;
            let found = run_check(&st, &d, force, &log).await?;
            Ok(Some(json!({ "updates": found })))
        },
    );
    Ok(jobs::started(id))
}

async fn run_check(state: &AppState, d: &Docker, force: bool, log: &JobLog) -> anyhow::Result<usize> {
    let containers = d
        .list_containers(Some(ListContainersOptions {
            all: true,
            ..Default::default()
        }))
        .await?;
    // Image name as the container was created with → container names.
    let mut by_image: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for c in containers {
        let Some(image) = c.image.filter(|i| !i.starts_with("sha256:") && valid_reference(i)) else {
            continue;
        };
        let name = c
            .names
            .and_then(|n| n.into_iter().next())
            .map(|n| n.trim_start_matches('/').to_string())
            .unwrap_or_default();
        by_image.entry(with_tag(&image)).or_default().push(name);
    }
    log.line(format!("Checking {} images", by_image.len()));

    let fresh: HashSet<String> = if force {
        HashSet::new()
    } else {
        let map = state.manage.updates.map.lock().await;
        map.iter()
            .filter(|(_, (at, _))| at.elapsed() < UPDATE_TTL)
            .map(|(k, _)| k.clone())
            .collect()
    };

    let todo: Vec<(String, Vec<String>)> = by_image.into_iter().filter(|(i, _)| !fresh.contains(i)).collect();
    let results = check_images(state, d, todo).await;

    let mut found = 0;
    for r in results {
        match (&r.error, r.update) {
            (Some(e), _) => log.line(format!("  {}: couldn't check ({e})", r.image)),
            (None, true) => {
                found += 1;
                log.line(format!("  {}: update available", r.image))
            }
            (None, false) => log.line(format!("  {}: up to date", r.image)),
        }
    }
    log.line(format!("{found} update(s) available"));
    Ok(found)
}

/// Asks the registries about each image (four at a time) and remembers the answers for the
/// Images page.
pub async fn check_images(state: &AppState, d: &Docker, todo: Vec<(String, Vec<String>)>) -> Vec<UpdateStatus> {
    let results: Vec<UpdateStatus> = futures_util::stream::iter(todo)
        .map(|(image, containers)| async move {
            let status = check_one(state, d, &image).await;
            let checked = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            match status {
                Ok((update, digest)) => UpdateStatus {
                    image,
                    update,
                    error: None,
                    checked,
                    containers,
                    digest,
                },
                Err(e) => UpdateStatus {
                    image,
                    update: false,
                    error: Some(e),
                    checked,
                    containers,
                    digest: String::new(),
                },
            }
        })
        .buffer_unordered(4)
        .collect()
        .await;
    let mut map = state.manage.updates.map.lock().await;
    for r in &results {
        map.insert(r.image.clone(), (Instant::now(), r.clone()));
    }
    results
}

async fn check_one(state: &AppState, d: &Docker, image: &str) -> Result<(bool, String), String> {
    let local = d
        .inspect_image(image, None::<bollard::query_parameters::InspectImageOptions>)
        .await
        .map_err(|e| AppError::from(e).1)?;
    let local_digests: Vec<String> = local
        .repo_digests
        .unwrap_or_default()
        .into_iter()
        .filter_map(|r| r.split_once('@').map(|(_, d)| d.to_string()))
        .collect();
    if local_digests.is_empty() {
        return Err("built locally, no registry digest".into());
    }
    let creds = state.manage.registries.creds_for_image(image).await;
    let remote = tokio::time::timeout(Duration::from_secs(20), d.inspect_registry_image(image, creds))
        .await
        .map_err(|_| "registry did not answer in time".to_string())?
        .map_err(|e| AppError::from(e).1)?;
    let digest = remote.descriptor.digest.unwrap_or_default();
    if digest.is_empty() {
        return Err("registry sent no digest".into());
    }
    Ok((!local_digests.contains(&digest), digest))
}

#[derive(Deserialize)]
pub struct UpdateInput {
    image: String,
}

/// Pulls a newer version of an image and moves every container on it over: compose
/// containers by redeploying their stack, standalone ones by recreating them.
pub async fn update(State(state): State<AppState>, Json(input): Json<UpdateInput>) -> AppResult<Json<Value>> {
    let d = manage(&state)?.clone();
    let image = with_tag(input.image.trim());
    if !valid_reference(&image) {
        return Err(AppError::bad_request("bad image name"));
    }
    let st = state.clone();
    let id = state.manage.jobs.spawn(
        "update",
        format!("Update {image}"),
        image.clone(),
        move |log| async move {
            pull_image(&st, &d, &image, &log).await?;
            let containers = d
                .list_containers(Some(ListContainersOptions {
                    all: true,
                    ..Default::default()
                }))
                .await?;
            let mut stacks: BTreeMap<String, ()> = BTreeMap::new();
            let mut standalone = Vec::new();
            for c in containers {
                if c.image.as_deref().map(with_tag).as_deref() != Some(image.as_str()) {
                    continue;
                }
                let labels = c.labels.unwrap_or_default();
                match labels.get("com.docker.compose.project") {
                    Some(p) => {
                        stacks.insert(p.clone(), ());
                    }
                    None => standalone.push(c.id.unwrap_or_default()),
                }
            }
            for stack in stacks.keys() {
                log.line(format!("Redeploying stack {stack}"));
                super::stacks::redeploy_for_update(&st, stack, &[], &log).await?;
            }
            for id in standalone {
                super::containers::recreate_with(&st, &d, &id, None, false, &log).await?;
            }
            st.manage.updates.forget(&image).await;
            st.docker_cache.invalidate_list().await;
            log.line("Done");
            Ok(None)
        },
    );
    Ok(jobs::started(id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_latest_tag() {
        assert_eq!(with_tag("nginx"), "nginx:latest");
        assert_eq!(with_tag("nginx:1.27"), "nginx:1.27");
        assert_eq!(with_tag("localhost:5000/app"), "localhost:5000/app:latest");
        assert_eq!(with_tag("ghcr.io/a/b@sha256:abc"), "ghcr.io/a/b@sha256:abc");
    }

    #[test]
    fn rejects_bad_references() {
        assert!(valid_reference("ghcr.io/home-assistant/home-assistant:stable"));
        assert!(!valid_reference("--help"));
        assert!(!valid_reference("a b"));
        assert!(!valid_reference(""));
    }
}
