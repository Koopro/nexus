//! HTTP API. The hub keeps plans (`/api/backups...`, panel session); every machine can make and
//! restore archives (`/api/v1/backup/...`, agent token).

use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, Path, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{
    coverage_run, drill, engine, last_success,
    model::{Destination, ENCRYPTED, Plan, RestoreItem, RestoreSpec, Spec},
    node_call, now, start_restore, start_run,
};
use crate::{
    AppState,
    auth::Principal,
    error::{AppError, AppResult},
    nodes::LOCAL,
    users::Role,
};

pub fn hub_routes() -> Router<AppState> {
    Router::new()
        .route("/api/backups", get(list).post(create))
        .route("/api/backups/test", post(test))
        .route("/api/backups/{id}", get(detail).put(update).delete(remove))
        .route("/api/backups/{id}/run", post(run_now))
        .route("/api/backups/{id}/archives", get(archives))
        .route("/api/backups/{id}/restore", post(restore))
        .route(
            "/api/backups/{id}/restore-drill",
            post(restore_drill).layer(DefaultBodyLimit::max(4096)),
        )
}

pub fn agent_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/backup/run", post(agent_run))
        .route("/api/v1/backup/restore", post(agent_restore))
        .route("/api/v1/backup/archives", post(agent_archives))
        .route("/api/v1/backup/test", post(agent_test))
}

fn new_id() -> String {
    let mut b = [0u8; 4];
    rand::fill(&mut b);
    hex::encode(b)
}

fn slug(name: &str) -> String {
    let s: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let s = s.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-");
    let s: String = s.chars().take(40).collect();
    if s.is_empty() { "backup".into() } else { s }
}

fn view(st: &AppState, p: &Plan) -> Value {
    let history = st.backups.history(&p.id);
    let mut v = serde_json::to_value(p.redacted()).unwrap_or_default();
    v["next_run"] = json!(st.backups.next_run(p));
    v["running"] = json!(st.backups.running_job(&p.id));
    v["last"] = json!(history.last());
    v["last_success"] = json!(last_success(&history, p.freshness_scope));
    v["coverage_run"] = json!(
        coverage_run(&history, p.freshness_scope, &p.items)
            .map(|r| json!({ "started": r.started, "finished": r.finished }))
    );
    v["target"] = json!(p.destination.describe());
    v
}

async fn list(State(st): State<AppState>) -> Json<Value> {
    let plans = st.backups.plans.read().await;
    Json(json!(plans.iter().map(|p| view(&st, p)).collect::<Vec<_>>()))
}

async fn detail(State(st): State<AppState>, Path(id): Path<String>) -> AppResult<Json<Value>> {
    let plans = st.backups.plans.read().await;
    let p = plans
        .iter()
        .find(|p| p.id == id)
        .ok_or_else(|| AppError::not_found("no such backup plan"))?;
    let mut v = view(&st, p);
    let mut history = st.backups.history(&id);
    history.reverse();
    history.truncate(100);
    v["history"] = json!(history);
    v["restore_drill"] = json!(drill_available(&st, p));
    Ok(Json(v))
}

async fn check_node(st: &AppState, node: &str) -> AppResult<()> {
    if node != LOCAL && st.registry.get(node).await.is_none() {
        return Err(AppError::bad_request("unknown machine"));
    }
    Ok(())
}

async fn create(State(st): State<AppState>, Json(mut p): Json<Plan>) -> AppResult<Json<Value>> {
    p.id = new_id();
    p.prefix = format!("{}-{}", slug(&p.name), p.id);
    p.updated = now();
    p.freshness_scope = 0;
    p.keep_secrets(None);
    p.validate().map_err(AppError::bad_request)?;
    check_node(&st, &p.node).await?;
    let mut plans = st.backups.plans.write().await;
    let mut next = plans.clone();
    next.push(p.clone());
    st.backups.save(&next).await?;
    *plans = next;
    tracing::info!("backup plan {} added", p.id);
    Ok(Json(view(&st, &p)))
}

async fn update(State(st): State<AppState>, Path(id): Path<String>, Json(mut p): Json<Plan>) -> AppResult<Json<Value>> {
    let mut plans = st.backups.plans.write().await;
    let pos = plans
        .iter()
        .position(|x| x.id == id)
        .ok_or_else(|| AppError::not_found("no such backup plan"))?;
    let old = &plans[pos];
    p.id = id;
    p.prefix = old.prefix.clone();
    p.keep_secrets(Some(old));
    // Only a changed schedule restarts its clock; pausing and renaming keep it.
    p.updated = if p.schedule.mode != old.schedule.mode
        || p.schedule.time != old.schedule.time
        || p.schedule.days != old.schedule.days
        || p.schedule.every_hours != old.schedule.every_hours
    {
        now()
    } else {
        old.updated
    };
    p.validate().map_err(AppError::bad_request)?;
    check_node(&st, &p.node).await?;
    p.freshness_scope =
        old.freshness_scope + u64::from(p.node != old.node || p.items != old.items || p.destination != old.destination);
    let mut next = plans.clone();
    next[pos] = p.clone();
    st.backups.save(&next).await?;
    *plans = next;
    Ok(Json(view(&st, &p)))
}

async fn remove(State(st): State<AppState>, Path(id): Path<String>) -> AppResult<Json<Value>> {
    let mut plans = st.backups.plans.write().await;
    let next: Vec<Plan> = plans.iter().filter(|p| p.id != id).cloned().collect();
    if next.len() == plans.len() {
        return Err(AppError::not_found("no such backup plan"));
    }
    st.backups.save(&next).await?;
    *plans = next;
    st.backups.forget(&id);
    // Archives at the destination stay: deleting someone's backups is never a side effect.
    Ok(Json(json!({ "ok": true })))
}

async fn plan(st: &AppState, id: &str) -> AppResult<Plan> {
    st.backups
        .plans
        .read()
        .await
        .iter()
        .find(|p| p.id == id)
        .cloned()
        .ok_or_else(|| AppError::not_found("no such backup plan"))
}

fn busy(st: &AppState, id: &str) -> AppResult<()> {
    if let Some(job) = st.backups.running_job(id) {
        return Err(AppError::new(
            axum::http::StatusCode::CONFLICT,
            format!("this plan is already running (job {job})"),
        ));
    }
    Ok(())
}

async fn run_now(State(st): State<AppState>, Path(id): Path<String>) -> AppResult<Json<Value>> {
    let p = plan(&st, &id).await?;
    busy(&st, &id)?;
    Ok(Json(json!({ "job": start_run(&st, &p, "manual") })))
}

/// Calls a node's `/api/v1/backup/{what}`, or the same code here for this machine.
async fn on_node(st: &AppState, node: &str, what: &str, body: Value) -> AppResult<Value> {
    if node == LOCAL {
        return match what {
            "archives" => local_archives(st, serde_json::from_value(body).map_err(anyhow::Error::from)?).await,
            _ => local_test(st, serde_json::from_value(body).map_err(anyhow::Error::from)?).await,
        };
    }
    let n = st
        .registry
        .get(node)
        .await
        .ok_or_else(|| AppError::bad_request("machine was removed"))?;
    node_call(
        st,
        &n,
        reqwest::Method::POST,
        &format!("/api/v1/backup/{what}"),
        Some(&body),
    )
    .await
    .map_err(|e| AppError::new(axum::http::StatusCode::BAD_GATEWAY, format!("{e:#}")))
}

async fn archives(State(st): State<AppState>, Path(id): Path<String>) -> AppResult<Json<Value>> {
    let p = plan(&st, &id).await?;
    let mut v = on_node(
        &st,
        &p.node,
        "archives",
        json!({ "destination": p.destination, "prefix": p.prefix }),
    )
    .await?;
    // What each archive holds, from the run that made it.
    let history = st.backups.history(&id);
    if let Some(list) = v["archives"].as_array_mut() {
        for a in list {
            let name = a["name"].as_str().unwrap_or_default();
            let items = history
                .iter()
                .rev()
                .find(|r| r.file == name)
                .map(|r| r.items.clone())
                .unwrap_or_else(|| p.items.clone());
            let eligible = if drill_available(&st, &p) {
                history
                    .iter()
                    .rev()
                    .find(|r| {
                        r.file == name && !name.ends_with(ENCRYPTED) && r.ok && r.freshness_scope == p.freshness_scope
                    })
                    .filter(|r| {
                        r.size == a["size"].as_u64().unwrap_or_default() && (1..=drill::MAX_ARCHIVE).contains(&r.size)
                    })
                    .map(|r| {
                        r.items
                            .iter()
                            .filter_map(|item| match item {
                                super::model::Item::Volume { name } if p.items.contains(item) => Some(name),
                                _ => None,
                            })
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default()
            } else {
                vec![]
            };
            a["items"] = json!(items);
            a["drill_volumes"] = json!(eligible);
        }
    }
    Ok(Json(v))
}

#[derive(Deserialize)]
struct RestoreBody {
    file: String,
    items: Vec<RestoreItem>,
    #[serde(default)]
    stop_containers: bool,
    /// Restore on another machine than the plan's (e.g. moving to new hardware).
    #[serde(default)]
    node: Option<String>,
    /// For an archive made with an earlier passphrase than the plan's.
    #[serde(default)]
    passphrase: String,
}

async fn restore(
    State(st): State<AppState>,
    Path(id): Path<String>,
    Json(b): Json<RestoreBody>,
) -> AppResult<Json<Value>> {
    let p = plan(&st, &id).await?;
    busy(&st, &id)?;
    if b.items.is_empty() {
        return Err(AppError::bad_request("pick at least one thing to restore"));
    }
    if !super::model::valid_archive_name(&b.file) || !b.file.starts_with(&p.prefix) {
        return Err(AppError::bad_request("that archive does not belong to this plan"));
    }
    let node = b.node.filter(|n| !n.is_empty()).unwrap_or_else(|| p.node.clone());
    check_node(&st, &node).await?;
    let spec = RestoreSpec {
        destination: p.destination.clone(),
        file: b.file,
        items: b.items,
        stop_containers: b.stop_containers,
        passphrase: if b.passphrase.is_empty() {
            p.passphrase.clone()
        } else {
            b.passphrase
        },
    };
    tracing::warn!(plan = %p.id, file = %spec.file, %node, "restore started");
    Ok(Json(json!({ "job": start_restore(&st, &p, &node, spec) })))
}

fn drill_available(st: &AppState, plan: &Plan) -> bool {
    st.cfg.features.restore_drill
        && st.cfg.features.backup
        && st.cfg.features.docker
        && st.cfg.features.docker_manage
        && st.docker.is_some()
        && plan.node == LOCAL
        && matches!(plan.destination, Destination::Local { .. })
}

async fn restore_drill(
    State(st): State<AppState>,
    Extension(who): Extension<Principal>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(req): Json<drill::Request>,
) -> AppResult<Json<Value>> {
    if !matches!(who, Principal::User(u) if u.role == Role::Admin)
        || !crate::database_browser::is_secure_origin(&headers)
    {
        return Err(AppError::forbidden(
            "Use an administrator session over HTTPS or local loopback.",
        ));
    }
    let p = plan(&st, &id).await?;
    if !drill_available(&st, &p) {
        return Err(AppError::forbidden("This plan does not support a local restore drill."));
    }
    if !req.valid() || super::model::archive_time(&p.prefix, &req.file).is_none() {
        return Err(AppError::bad_request("Invalid restore drill selection."));
    }
    let history = st.backups.history(&id);
    let volume = super::model::Item::Volume {
        name: req.volume.clone(),
    };
    let run = history
        .iter()
        .rev()
        .find(|r| {
            r.ok && r.file == req.file
                && r.freshness_scope == p.freshness_scope
                && (1..=drill::MAX_ARCHIVE).contains(&r.size)
                && p.items.contains(&volume)
                && r.items.contains(&volume)
        })
        .ok_or_else(|| AppError::bad_request("The recorded archive or volume is not eligible for a drill."))?;
    let Destination::Local { path } = p.destination else {
        return Err(AppError::bad_request("A folder archive is required."));
    };
    busy(&st, &p.id)?;
    let slot = drill::SLOT
        .try_acquire()
        .map_err(|_| AppError::new(StatusCode::CONFLICT, "A restore drill is already running."))?;
    let size = run.size;
    let state = st.clone();
    let job = st.manage.jobs.spawn(
        "restore-drill",
        "Restore drill",
        format!("restore-drill:{}", p.id),
        move |log| async move {
            let _slot = slot;
            drill::run(&state, req, path.into(), size, &log).await
        },
    );
    Ok(Json(json!({ "job": job })))
}

#[derive(Deserialize)]
struct TestBody {
    /// The plan being edited, if it exists already (to reuse its stored secrets).
    #[serde(default)]
    id: Option<String>,
    #[serde(default = "local")]
    node: String,
    destination: Destination,
}

fn local() -> String {
    LOCAL.into()
}

async fn test(State(st): State<AppState>, Json(mut b): Json<TestBody>) -> AppResult<Json<Value>> {
    let old = match &b.id {
        Some(id) => plan(&st, id).await.ok().map(|p| p.destination),
        None => None,
    };
    b.destination.keep_secrets(old.as_ref());
    b.destination.validate().map_err(AppError::bad_request)?;
    check_node(&st, &b.node).await?;
    let v = on_node(&st, &b.node, "test", json!({ "destination": b.destination })).await?;
    Ok(Json(v))
}

// ---------------------------------------------------------------------------------------------
// Agent side

fn enabled(st: &AppState) -> AppResult<()> {
    if !st.cfg.features.backup {
        return Err(AppError::forbidden(
            "backups are turned off on this machine (features.backup)",
        ));
    }
    Ok(())
}

async fn agent_run(State(st): State<AppState>, Json(body): Json<Value>) -> AppResult<Json<Value>> {
    enabled(&st)?;
    let spec = Spec::from_wire(body).map_err(AppError::bad_request)?;
    let target = format!("backup-run:{}", spec.prefix);
    if let Some(job) = st.manage.jobs.running_for(&target) {
        return Ok(Json(json!({ "job": job })));
    }
    let s = st.clone();
    let job = st.manage.jobs.spawn(
        "backup",
        format!("Backup {}", spec.plan),
        target,
        move |log| async move { engine::run(&s, &spec, &log).await.map(Some) },
    );
    Ok(Json(json!({ "job": job })))
}

async fn agent_restore(State(st): State<AppState>, Json(spec): Json<RestoreSpec>) -> AppResult<Json<Value>> {
    enabled(&st)?;
    let s = st.clone();
    let job = st.manage.jobs.spawn(
        "restore",
        format!("Restore {}", spec.file),
        "backup-restore",
        move |log| async move { engine::restore(&s, &spec, &log).await.map(Some) },
    );
    Ok(Json(json!({ "job": job })))
}

#[derive(Deserialize)]
struct ArchivesBody {
    destination: Destination,
    prefix: String,
}

async fn local_archives(st: &AppState, b: ArchivesBody) -> AppResult<Value> {
    enabled(st)?;
    let (list, free) = engine::list(st, &b.destination, &b.prefix)
        .await
        .map_err(|e| AppError::new(axum::http::StatusCode::BAD_GATEWAY, format!("{e:#}")))?;
    Ok(json!({ "archives": list, "free": free }))
}

async fn agent_archives(State(st): State<AppState>, Json(b): Json<ArchivesBody>) -> AppResult<Json<Value>> {
    local_archives(&st, b).await.map(Json)
}

#[derive(Deserialize)]
struct DestBody {
    destination: Destination,
}

async fn local_test(st: &AppState, b: DestBody) -> AppResult<Value> {
    enabled(st)?;
    engine::test(st, &b.destination)
        .await
        .map_err(|e| AppError::bad_request(format!("{e:#}")))
}

async fn agent_test(State(st): State<AppState>, Json(b): Json<DestBody>) -> AppResult<Json<Value>> {
    local_test(&st, b).await.map(Json)
}

#[cfg(test)]
mod tests {
    #[test]
    fn slugs() {
        assert_eq!(super::slug("Nächtliches NAS-Backup!"), "n-chtliches-nas-backup");
        assert_eq!(super::slug("  "), "backup");
    }
}
