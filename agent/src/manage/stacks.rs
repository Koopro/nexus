//! Compose stacks: create, edit, deploy, update, stop and remove, and take over stacks that
//! were started elsewhere (by hand, or by Portainer).
//!
//! A stack Nexus manages lives in `data_dir/stacks/<name>/` as `compose.yaml`, `.env` and
//! `stack.json`. The compose project name is the stack name, so `docker compose ls` and the
//! container labels agree with what the panel shows.

use std::{
    collections::BTreeMap,
    path::{Path as FsPath, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use axum::{
    Json,
    extract::{Path, Query, State},
};
use bollard::{
    Docker,
    query_parameters::{
        ListContainersOptions, RemoveContainerOptions, RestartContainerOptions, StartContainerOptions,
        StopContainerOptions,
    },
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{JobLog, compose, docker, git, jobs, manage};
use crate::{
    AppState,
    error::{AppError, AppResult},
};

mod live;
pub use live::live_summary;
mod logs;
pub use logs::stack_container_logs;

const COMPOSE_FILE: &str = "compose.yaml";
const ENV_FILE: &str = ".env";
const META_FILE: &str = "stack.json";
/// Biggest compose or env file accepted.
const MAX_FILE: usize = 512 * 1024;

#[derive(Default, Serialize, Deserialize)]
struct Meta {
    created: u64,
    updated: u64,
    /// Where relative paths in the compose file point. Set when a stack is taken over whose
    /// file uses `./data`-style paths, so they keep pointing at the old folder.
    project_dir: Option<PathBuf>,
    /// The file the stack was taken over from.
    adopted_from: Option<String>,
    /// Last successful deploy.
    deployed: Option<u64>,
    /// The Git repository its compose file is taken from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    git: Option<git::Source>,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Compose project names: lowercase letters, digits, '-' and '_', starting with a letter or
/// digit. Also keeps the name safe as a folder name.
pub fn valid_stack_name(s: &str) -> bool {
    let mut chars = s.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_lowercase() || c.is_ascii_digit())
        && s.len() <= 63
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

fn checked_name(name: &str) -> AppResult<&str> {
    if valid_stack_name(name) {
        Ok(name)
    } else {
        Err(AppError::bad_request(
            "Stack names use lowercase letters, digits, '-' and '_', starting with a letter or digit",
        ))
    }
}

struct Stored {
    dir: PathBuf,
}

impl Stored {
    fn new(state: &AppState, name: &str) -> Self {
        Self {
            dir: state.manage.stacks_dir.join(name),
        }
    }
    fn exists(&self) -> bool {
        self.dir.join(COMPOSE_FILE).is_file()
    }
    fn compose(&self) -> PathBuf {
        self.dir.join(COMPOSE_FILE)
    }
    fn env(&self) -> PathBuf {
        self.dir.join(ENV_FILE)
    }
    async fn meta(&self) -> Meta {
        tokio::fs::read(self.dir.join(META_FILE))
            .await
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }
    async fn save_meta(&self, meta: &Meta) -> anyhow::Result<()> {
        super::write_private(&self.dir.join(META_FILE), &serde_json::to_vec_pretty(meta)?).await
    }
    async fn write(&self, compose: &str, env: &str) -> anyhow::Result<()> {
        tokio::fs::create_dir_all(&self.dir).await?;
        super::write_private(&self.compose(), compose.as_bytes()).await?;
        // Env files hold passwords; private like the rest.
        super::write_private(&self.env(), env.as_bytes()).await?;
        Ok(())
    }
    fn run(&self, name: &str, meta: &Meta) -> compose::Run {
        compose::Run {
            project: name.into(),
            file: self.compose(),
            project_dir: meta.project_dir.clone(),
            env_file: Some(self.env()),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Listing

#[derive(Default, Serialize)]
struct StackRow {
    name: String,
    /// Nexus has the compose file and can edit and redeploy it.
    managed: bool,
    running: usize,
    total: usize,
    services: Vec<String>,
    /// Compose file the containers were started from, as their labels say.
    config_files: Option<String>,
    /// Who started it, when Nexus can tell: "portainer", "nexus", or nothing.
    origin: Option<String>,
    updated: Option<u64>,
    deployed: Option<u64>,
}

async fn project_containers(d: &Docker, project: Option<&str>) -> AppResult<Vec<bollard::models::ContainerSummary>> {
    let mut filters = std::collections::HashMap::new();
    filters.insert(
        "label".to_string(),
        vec![match project {
            Some(p) => format!("com.docker.compose.project={p}"),
            None => "com.docker.compose.project".to_string(),
        }],
    );
    Ok(d.list_containers(Some(ListContainersOptions {
        all: true,
        filters: Some(filters),
        ..Default::default()
    }))
    .await?)
}

fn origin_of(working_dir: Option<&String>, managed: bool) -> Option<String> {
    if managed {
        return Some("nexus".into());
    }
    working_dir
        .filter(|w| w.starts_with("/data/compose/"))
        .map(|_| "portainer".into())
}

pub async fn list(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let d = docker(&state)?;
    let mut rows: BTreeMap<String, StackRow> = BTreeMap::new();

    if let Ok(mut dir) = tokio::fs::read_dir(&state.manage.stacks_dir).await {
        while let Ok(Some(e)) = dir.next_entry().await {
            let name = e.file_name().to_string_lossy().to_string();
            let stored = Stored { dir: e.path() };
            if !valid_stack_name(&name) || !stored.exists() {
                continue;
            }
            let meta = stored.meta().await;
            rows.insert(
                name.clone(),
                StackRow {
                    name,
                    managed: true,
                    origin: Some("nexus".into()),
                    updated: Some(meta.updated),
                    deployed: meta.deployed,
                    ..Default::default()
                },
            );
        }
    }

    for c in project_containers(d, None).await? {
        let labels = c.labels.unwrap_or_default();
        let Some(project) = labels.get("com.docker.compose.project") else {
            continue;
        };
        let row = rows.entry(project.clone()).or_insert_with(|| StackRow {
            name: project.clone(),
            origin: origin_of(labels.get("com.docker.compose.project.working_dir"), false),
            ..Default::default()
        });
        row.total += 1;
        if c.state.map(|s| s.to_string()).as_deref() == Some("running") {
            row.running += 1;
        }
        if let Some(s) = labels.get("com.docker.compose.service")
            && !row.services.contains(s)
        {
            row.services.push(s.clone());
        }
        if row.config_files.is_none() {
            row.config_files = labels.get("com.docker.compose.project.config_files").cloned();
        }
    }
    let mut out: Vec<StackRow> = rows.into_values().collect();
    for r in &mut out {
        r.services.sort();
    }
    Ok(Json(json!({
        "stacks": out,
        "compose": compose::available().await,
    })))
}

// ---------------------------------------------------------------------------------------------
// Finding compose files of stacks started elsewhere

/// The compose file of a project Nexus doesn't manage, read from where its labels say.
/// Portainer keeps its files inside its own container (`/data/compose/<id>/`); such paths are
/// translated through that container's mounts to where they are on the host.
async fn find_external_files(
    d: &Docker,
    labels: &std::collections::HashMap<String, String>,
) -> Option<(PathBuf, PathBuf)> {
    let files = labels.get("com.docker.compose.project.config_files")?;
    // Several files merged together can't be edited as one; take the first only if alone.
    let file = files.split(',').next()?.trim();
    if files.contains(',') || file.is_empty() {
        return None;
    }
    let file = PathBuf::from(file);
    if file.is_file() {
        let dir = file.parent()?.to_path_buf();
        return Some((file, dir));
    }
    // Translate through other containers' mounts.
    let all = d
        .list_containers(Some(ListContainersOptions {
            all: true,
            ..Default::default()
        }))
        .await
        .ok()?;
    for c in all {
        for m in c.mounts.unwrap_or_default() {
            let (Some(dest), Some(src)) = (m.destination, m.source) else {
                continue;
            };
            if let Ok(rest) = file.strip_prefix(&dest) {
                let candidate = PathBuf::from(&src).join(rest);
                if candidate.is_file() {
                    let dir = candidate.parent()?.to_path_buf();
                    return Some((candidate, dir));
                }
            }
        }
    }
    None
}

/// Env file next to a compose file: `.env`, or `stack.env` which Portainer writes.
async fn read_env_near(dir: &FsPath) -> String {
    for name in [".env", "stack.env"] {
        if let Ok(s) = tokio::fs::read_to_string(dir.join(name)).await
            && s.len() <= MAX_FILE
        {
            return s;
        }
    }
    String::new()
}

/// Whether a compose file mounts paths relative to its folder.
pub fn uses_relative_paths(compose: &str) -> bool {
    compose.lines().any(|l| {
        let t = l.trim_start().trim_start_matches("- ").trim_start_matches(['"', '\'']);
        t.starts_with("./")
            || t.starts_with("../")
            || t.starts_with("source: ./")
            || t.starts_with("source: ../")
            || t.starts_with("context: .")
            || t.starts_with("env_file: ./")
            || t == "context: ."
    })
}

// ---------------------------------------------------------------------------------------------
// One stack

#[derive(Serialize)]
struct ContainerBrief {
    id: String,
    name: String,
    service: String,
    image: String,
    state: String,
    status: String,
}

pub async fn get(State(state): State<AppState>, Path(name): Path<String>) -> AppResult<Json<Value>> {
    let d = docker(&state)?;
    let name = checked_name(&name)?;
    let stored = Stored::new(&state, name);
    let containers = project_containers(d, Some(name)).await?;
    if !stored.exists() && containers.is_empty() {
        return Err(AppError::not_found(format!("No stack named {name}")));
    }
    let first_labels = containers.first().and_then(|c| c.labels.clone()).unwrap_or_default();
    let mut briefs: Vec<ContainerBrief> = containers
        .into_iter()
        .map(|c| {
            let labels = c.labels.unwrap_or_default();
            ContainerBrief {
                id: c.id.unwrap_or_default(),
                name: c
                    .names
                    .and_then(|n| n.into_iter().next())
                    .map(|n| n.trim_start_matches('/').to_string())
                    .unwrap_or_default(),
                service: labels.get("com.docker.compose.service").cloned().unwrap_or_default(),
                image: c.image.unwrap_or_default(),
                state: c.state.map(|s| s.to_string()).unwrap_or_default(),
                status: c.status.unwrap_or_default(),
            }
        })
        .collect();
    briefs.sort_by(|a, b| a.service.cmp(&b.service).then(a.name.cmp(&b.name)));

    if stored.exists() {
        let meta = stored.meta().await;
        let compose = tokio::fs::read_to_string(stored.compose())
            .await
            .map_err(anyhow::Error::from)?;
        let env = tokio::fs::read_to_string(stored.env()).await.unwrap_or_default();
        return Ok(Json(json!({
            "name": name,
            "managed": true,
            "compose": compose,
            "env": env,
            "containers": briefs,
            "project_dir": meta.project_dir,
            "adopted_from": meta.adopted_from,
            "updated": meta.updated,
            "deployed": meta.deployed,
            "git": meta.git.as_ref().map(|g| g.view(&compose)),
            "job": state.manage.jobs.running_for(&format!("stack:{name}")),
        })));
    }

    // Started elsewhere: show its file read-only if it can be found.
    let found = find_external_files(d, &first_labels).await;
    let (compose, env) = match &found {
        Some((file, dir)) => (
            tokio::fs::read_to_string(file)
                .await
                .ok()
                .filter(|s| s.len() <= MAX_FILE),
            read_env_near(dir).await,
        ),
        None => (None, String::new()),
    };
    Ok(Json(json!({
        "name": name,
        "managed": false,
        "origin": origin_of(first_labels.get("com.docker.compose.project.working_dir"), false),
        "config_files": first_labels.get("com.docker.compose.project.config_files"),
        "compose": compose,
        "env": env,
        "containers": briefs,
        "job": state.manage.jobs.running_for(&format!("stack:{name}")),
    })))
}

#[derive(Deserialize)]
pub struct StackInput {
    name: Option<String>,
    compose: String,
    #[serde(default)]
    env: String,
    /// Deploy right after saving.
    #[serde(default)]
    deploy: bool,
    /// With `deploy`: pull images even if they are already here.
    #[serde(default)]
    pull: bool,
    /// Where the file was taken from. Left out: stays as it is.
    #[serde(default)]
    git: Option<git::Source>,
    /// The stack no longer follows its repository.
    #[serde(default)]
    git_off: bool,
}

/// The stored repository of a stack, with its token.
pub async fn git_source(state: &AppState, name: &str) -> AppResult<Option<git::Source>> {
    Ok(Stored::new(state, checked_name(name)?).meta().await.git)
}

fn check_files(input: &StackInput) -> AppResult<()> {
    if input.compose.trim().is_empty() {
        return Err(AppError::bad_request("The compose file is empty"));
    }
    if input.compose.len() > MAX_FILE || input.env.len() > MAX_FILE {
        return Err(AppError::bad_request("The file is too big"));
    }
    if input.compose.contains('\0') || input.env.contains('\0') {
        return Err(AppError::bad_request("The file contains a NUL byte"));
    }
    Ok(())
}

/// Saves the files, checks them with `docker compose config`, and puts the old ones back if
/// compose rejects them.
async fn store(state: &AppState, name: &str, input: &StackInput, new: bool) -> AppResult<()> {
    let stored = Stored::new(state, name);
    if new && stored.exists() {
        return Err(AppError::bad_request(format!("A stack named {name} already exists")));
    }
    let mut source = input.git.clone();
    if let Some(s) = &mut source {
        s.keep_token(stored.meta().await.git.as_ref())
            .map_err(AppError::bad_request)?;
    }
    let previous = if stored.exists() {
        Some((
            tokio::fs::read_to_string(stored.compose()).await.unwrap_or_default(),
            tokio::fs::read_to_string(stored.env()).await.unwrap_or_default(),
        ))
    } else {
        None
    };
    stored.write(&input.compose, &input.env).await?;
    let mut meta = stored.meta().await;
    if let Err(e) = stored.run(name, &meta).validate(state).await {
        match previous {
            Some((c, env)) => stored.write(&c, &env).await?,
            None => {
                let _ = tokio::fs::remove_dir_all(&stored.dir).await;
            }
        }
        if e.contains(compose::MISSING) {
            return Err(AppError::unavailable(e));
        }
        return Err(AppError::bad_request(e));
    }
    let t = now();
    if meta.created == 0 {
        meta.created = t;
    }
    meta.updated = t;
    if input.git_off {
        meta.git = None;
    } else if source.is_some() {
        meta.git = source;
    }
    stored.save_meta(&meta).await?;
    Ok(())
}

pub async fn create(State(state): State<AppState>, Json(input): Json<StackInput>) -> AppResult<Json<Value>> {
    manage(&state)?;
    let name = input.name.clone().unwrap_or_default();
    let name = checked_name(name.trim())?.to_string();
    check_files(&input)?;
    if !project_containers(manage(&state)?, Some(&name)).await?.is_empty() {
        return Err(AppError::bad_request(format!(
            "Containers of a stack named {name} already run here. Open that stack and take it over instead."
        )));
    }
    store(&state, &name, &input, true).await?;
    tracing::info!(stack = %name, "stack created");
    let job = input.deploy.then(|| start_action(&state, &name, "deploy", input.pull));
    Ok(Json(json!({ "name": name, "job": job })))
}

pub async fn save(
    State(state): State<AppState>,
    Path(name): Path<String>,
    Json(input): Json<StackInput>,
) -> AppResult<Json<Value>> {
    manage(&state)?;
    let name = checked_name(&name)?.to_string();
    check_files(&input)?;
    if state.manage.jobs.running_for(&format!("stack:{name}")).is_some() {
        return Err(AppError::new(
            axum::http::StatusCode::CONFLICT,
            "This stack is busy. Wait for the running task to finish.",
        ));
    }
    // Saving over a stack that runs but isn't managed takes it over with the given file.
    store(&state, &name, &input, false).await?;
    let job = input.deploy.then(|| start_action(&state, &name, "deploy", input.pull));
    Ok(Json(json!({ "name": name, "job": job })))
}

/// Copies the compose file of a stack started elsewhere into Nexus, so it can be edited and
/// redeployed here. Running containers are not touched.
pub async fn adopt(State(state): State<AppState>, Path(name): Path<String>) -> AppResult<Json<Value>> {
    let d = manage(&state)?;
    let name = checked_name(&name)?.to_string();
    let stored = Stored::new(&state, &name);
    if stored.exists() {
        return Err(AppError::bad_request("Nexus already manages this stack"));
    }
    let containers = project_containers(d, Some(&name)).await?;
    let labels = containers
        .first()
        .and_then(|c| c.labels.clone())
        .ok_or_else(|| AppError::not_found("No containers of this stack are here"))?;
    let (file, dir) = find_external_files(d, &labels).await.ok_or_else(|| {
        AppError::not_found(
            "Nexus can't read this stack's compose file. Paste it into a new stack with the same name instead.",
        )
    })?;
    let compose = tokio::fs::read_to_string(&file).await.map_err(anyhow::Error::from)?;
    if compose.len() > MAX_FILE {
        return Err(AppError::bad_request("The compose file is too big"));
    }
    let env = read_env_near(&dir).await;
    stored.write(&compose, &env).await?;
    // Portainer stacks often use `env_file: stack.env`; keep that file next to the copy.
    if let Ok(s) = tokio::fs::read_to_string(dir.join("stack.env")).await {
        super::write_private(&stored.dir.join("stack.env"), s.as_bytes()).await?;
    }
    let relative = uses_relative_paths(&compose);
    let t = now();
    let meta = Meta {
        created: t,
        updated: t,
        project_dir: relative.then(|| dir.clone()),
        adopted_from: Some(file.display().to_string()),
        deployed: None,
        git: None,
    };
    stored.save_meta(&meta).await?;
    tracing::info!(stack = %name, from = %file.display(), "stack taken over");
    Ok(Json(json!({
        "name": name,
        "from": file,
        "project_dir": meta.project_dir,
    })))
}

#[derive(Deserialize)]
pub struct RemoveQuery {
    /// Also delete the stack's named volumes.
    volumes: Option<bool>,
}

/// Takes the stack down and forgets its files.
pub async fn remove(
    State(state): State<AppState>,
    Path(name): Path<String>,
    Query(q): Query<RemoveQuery>,
) -> AppResult<Json<Value>> {
    let d = manage(&state)?.clone();
    let name = checked_name(&name)?.to_string();
    let target = format!("stack:{name}");
    if let Some(job) = state.manage.jobs.running_for(&target) {
        return Ok(jobs::started(job));
    }
    let stored = Stored::new(&state, &name);
    let volumes = q.volumes.unwrap_or(false);
    let st = state.clone();
    let job = state.manage.jobs.spawn(
        "stack-remove",
        format!("Remove stack {name}"),
        target,
        move |log| async move {
            if stored.exists() {
                let meta = stored.meta().await;
                let mut args = vec!["down", "--remove-orphans"];
                if volumes {
                    args.push("--volumes");
                }
                stored.run(&name, &meta).exec(&st, &args, &log).await?;
                tokio::fs::remove_dir_all(&stored.dir).await?;
                log.line("Removed the stack's files");
            } else {
                down_external(&d, &name, &log).await?;
            }
            st.docker_cache.invalidate_list().await;
            Ok(None)
        },
    );
    Ok(jobs::started(job))
}

#[derive(Deserialize, Default)]
pub struct ActionInput {
    #[serde(default)]
    pull: bool,
}

pub async fn action(
    State(state): State<AppState>,
    Path((name, action)): Path<(String, String)>,
    body: Option<Json<ActionInput>>,
) -> AppResult<Json<Value>> {
    manage(&state)?;
    let name = checked_name(&name)?.to_string();
    if !matches!(
        action.as_str(),
        "deploy" | "update" | "start" | "stop" | "restart" | "down"
    ) {
        return Err(AppError::bad_request(format!("unknown action '{action}'")));
    }
    let stored = Stored::new(&state, &name);
    if !stored.exists() && matches!(action.as_str(), "deploy" | "update") {
        return Err(AppError::bad_request(
            "Nexus doesn't have this stack's compose file yet. Take the stack over first.",
        ));
    }
    if let Some(job) = state.manage.jobs.running_for(&format!("stack:{name}")) {
        return Ok(jobs::started(job));
    }
    let pull = body.map(|b| b.0.pull).unwrap_or(false);
    Ok(jobs::started(start_action(&state, &name, &action, pull)))
}

fn start_action(state: &AppState, name: &str, action: &str, pull: bool) -> String {
    let st = state.clone();
    let (name, action) = (name.to_string(), action.to_string());
    let title = match action.as_str() {
        "deploy" => format!("Deploy {name}"),
        "update" => format!("Update {name}"),
        "start" => format!("Start {name}"),
        "stop" => format!("Stop {name}"),
        "restart" => format!("Restart {name}"),
        _ => format!("Take down {name}"),
    };
    let target = format!("stack:{name}");
    state.manage.jobs.spawn("stack", title, target, move |log| async move {
        let d = st
            .docker
            .clone()
            .ok_or_else(|| anyhow::anyhow!("Docker is not reachable"))?;
        run_action(&st, &d, &name, &action, pull, &log).await?;
        st.docker_cache.invalidate_list().await;
        log.line("Done");
        Ok(None)
    })
}

async fn run_action(
    state: &AppState,
    d: &Docker,
    name: &str,
    action: &str,
    pull: bool,
    log: &JobLog,
) -> anyhow::Result<()> {
    let stored = Stored::new(state, name);
    if !stored.exists() {
        return external_action(d, name, action, log).await;
    }
    let mut meta = stored.meta().await;
    let run = stored.run(name, &meta);
    match action {
        "deploy" => {
            let mut args = vec!["up", "--detach", "--remove-orphans"];
            if pull {
                args.extend(["--pull", "always"]);
            }
            run.exec(state, &args, log).await?;
        }
        "update" => {
            run.exec(state, &["pull", "--ignore-buildable"], log).await?;
            run.exec(state, &["up", "--detach", "--remove-orphans"], log).await?;
        }
        "start" => run.exec(state, &["start"], log).await?,
        "stop" => run.exec(state, &["stop"], log).await?,
        "restart" => run.exec(state, &["restart"], log).await?,
        _ => run.exec(state, &["down", "--remove-orphans"], log).await?,
    }
    if matches!(action, "deploy" | "update") {
        meta.deployed = Some(now());
        stored.save_meta(&meta).await?;
    }
    Ok(())
}

/// Start, stop and restart for stacks without a compose file Nexus can use: done on the
/// containers directly, the way compose would.
async fn external_action(d: &Docker, name: &str, action: &str, log: &JobLog) -> anyhow::Result<()> {
    let err = |e: bollard::errors::Error| anyhow::anyhow!(AppError::from(e).1);
    let containers = project_containers(d, Some(name))
        .await
        .map_err(|e| anyhow::anyhow!(e.1))?;
    if containers.is_empty() {
        anyhow::bail!("No containers of {name} are here");
    }
    if action == "down" {
        return down_external(d, name, log).await;
    }
    for c in containers {
        let id = c.id.unwrap_or_default();
        let cname = c
            .names
            .and_then(|n| n.into_iter().next())
            .map(|n| n.trim_start_matches('/').to_string())
            .unwrap_or_default();
        let running = c.state.map(|s| s.to_string()).as_deref() == Some("running");
        match action {
            "start" if !running => {
                d.start_container(&id, None::<StartContainerOptions>)
                    .await
                    .map_err(err)?;
                log.line(format!("Started {cname}"));
            }
            "stop" if running => {
                d.stop_container(
                    &id,
                    Some(StopContainerOptions {
                        t: Some(10),
                        signal: None,
                    }),
                )
                .await
                .map_err(err)?;
                log.line(format!("Stopped {cname}"));
            }
            "restart" => {
                d.restart_container(
                    &id,
                    Some(RestartContainerOptions {
                        t: Some(10),
                        signal: None,
                    }),
                )
                .await
                .map_err(err)?;
                log.line(format!("Restarted {cname}"));
            }
            _ => {}
        }
    }
    Ok(())
}

async fn down_external(d: &Docker, name: &str, log: &JobLog) -> anyhow::Result<()> {
    let containers = project_containers(d, Some(name))
        .await
        .map_err(|e| anyhow::anyhow!(e.1))?;
    for c in containers {
        let id = c.id.unwrap_or_default();
        d.remove_container(
            &id,
            Some(RemoveContainerOptions {
                force: true,
                ..Default::default()
            }),
        )
        .await
        .map_err(|e| anyhow::anyhow!(AppError::from(e).1))?;
        log.line(format!("Removed {}", &id[..12.min(id.len())]));
    }
    // Compose's default network goes too, like `docker compose down` does.
    let _ = d.remove_network(&format!("{name}_default")).await;
    Ok(())
}

/// Used by image updates: pull and redeploy a stack Nexus manages, or for one it doesn't,
/// recreate its containers on the new image through the compose file if it can be found.
/// Brings a stack up again after an image was pulled, so containers on it are recreated. With
/// `services`, only those are touched (and nothing they depend on), for automatic updates.
pub async fn redeploy_for_update(
    state: &AppState,
    name: &str,
    services: &[String],
    log: &JobLog,
) -> anyhow::Result<()> {
    let mut args: Vec<&str> = vec!["up", "--detach"];
    if services.is_empty() {
        args.push("--remove-orphans");
    } else {
        args.push("--no-deps");
        args.extend(services.iter().map(String::as_str));
    }
    let d = state
        .docker
        .clone()
        .ok_or_else(|| anyhow::anyhow!("Docker is not reachable"))?;
    let stored = Stored::new(state, name);
    if stored.exists() {
        let meta = stored.meta().await;
        stored.run(name, &meta).exec(state, &args, log).await?;
        return Ok(());
    }
    let containers = project_containers(&d, Some(name))
        .await
        .map_err(|e| anyhow::anyhow!(e.1))?;
    let labels = containers.first().and_then(|c| c.labels.clone()).unwrap_or_default();
    match find_external_files(&d, &labels).await {
        Some((file, dir)) => {
            compose::Run {
                project: name.into(),
                env_file: Some(dir.join(".env")),
                file,
                project_dir: Some(dir),
            }
            .exec(state, &args, log)
            .await
        }
        None => anyhow::bail!(
            "can't find the compose file of stack {name}; take it over in Nexus, then update it from there"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stack_names() {
        assert!(valid_stack_name("media"));
        assert!(valid_stack_name("home-assistant_2"));
        assert!(!valid_stack_name("Media"));
        assert!(!valid_stack_name("../etc"));
        assert!(!valid_stack_name("-x"));
        assert!(!valid_stack_name(""));
    }

    #[test]
    fn spots_relative_paths() {
        assert!(uses_relative_paths(
            "services:\n  a:\n    volumes:\n      - ./data:/data\n"
        ));
        assert!(uses_relative_paths("      - \"../cfg:/cfg\"\n"));
        assert!(!uses_relative_paths(
            "services:\n  a:\n    volumes:\n      - /srv/data:/data\n      - db:/var/lib\n"
        ));
    }

    #[test]
    fn portainer_origin() {
        assert_eq!(
            origin_of(Some(&"/data/compose/12".to_string()), false).as_deref(),
            Some("portainer")
        );
        assert_eq!(origin_of(Some(&"/opt/app".to_string()), false), None);
    }
}
