//! Managing Docker beyond start/stop: compose stacks, images and updates, volumes, networks,
//! creating and editing containers, and registry logins. Everything Portainer was used for.
//!
//! Turned off with `features.docker_manage = false`; listing stays available with `docker`.

mod apps;
pub mod autoupdate;
mod compose;
mod containers;
mod git;
mod image_discovery;
mod images;
mod jobs;
mod registries;
mod resources;
mod scan;
mod stacks;
pub mod update_alerts;

use std::{path::Path as FsPath, sync::Arc};

use axum::{
    Router,
    routing::{get, post},
};
use bollard::Docker;

use crate::{
    AppState,
    error::{AppError, AppResult},
};

pub(crate) use containers::own_container_id;
pub use jobs::JobLog;

pub struct Manager {
    pub jobs: jobs::Jobs,
    registries: registries::Registries,
    stacks_dir: std::path::PathBuf,
    updates: images::UpdateCache,
    scans: scan::Scans,
    pub autoupdate: autoupdate::AutoUpdate,
    /// Hub only: which update events go to which notification channels.
    pub update_alerts: update_alerts::UpdateAlerts,
}

impl Manager {
    pub fn load(data_dir: &FsPath) -> anyhow::Result<Arc<Self>> {
        let stacks_dir = data_dir.join("stacks");
        std::fs::create_dir_all(&stacks_dir)?;
        Ok(Arc::new(Self {
            jobs: jobs::Jobs::default(),
            registries: registries::Registries::load(data_dir)?,
            stacks_dir,
            updates: images::UpdateCache::default(),
            scans: scan::Scans::new(data_dir),
            autoupdate: autoupdate::AutoUpdate::load(data_dir)?,
            update_alerts: update_alerts::UpdateAlerts::load(data_dir)?,
        }))
    }
}

/// Docker for reading.
pub fn docker(state: &AppState) -> AppResult<&Docker> {
    if !state.cfg.features.docker {
        return Err(AppError::forbidden("Docker control is disabled on this node"));
    }
    state
        .docker
        .as_ref()
        .ok_or_else(|| AppError::unavailable("Docker is not reachable on this node"))
}

/// Docker for changes: also needs `features.docker_manage`.
pub fn manage(state: &AppState) -> AppResult<&Docker> {
    let d = docker(state)?;
    if !state.cfg.features.docker_manage {
        return Err(AppError::forbidden(
            "Managing Docker (stacks, images, volumes, networks) is turned off on this node",
        ));
    }
    Ok(d)
}

/// Writes a file only the Nexus user can read, replacing it atomically.
pub async fn write_private(path: &FsPath, body: &[u8]) -> anyhow::Result<()> {
    let tmp = path.with_extension("tmp");
    {
        let mut opts = tokio::fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        opts.mode(0o600);
        let mut f = opts.open(&tmp).await?;
        tokio::io::AsyncWriteExt::write_all(&mut f, body).await?;
        f.sync_all().await?;
    }
    tokio::fs::rename(&tmp, path).await?;
    Ok(())
}

/// Hub routes for update notifications. The caller adds authentication.
pub fn hub_routes() -> Router<AppState> {
    Router::new().route("/api/update-alerts", get(update_alerts::get).put(update_alerts::put))
}

/// Routes under `/api/v1`. The caller adds authentication.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/jobs", get(jobs::list))
        .route("/api/v1/jobs/{id}", get(jobs::get))
        .route("/api/v1/docker/usage", get(resources::usage))
        .route("/api/v1/docker/prune", post(resources::prune))
        // Containers: the plain list, inspect, logs and actions live in docker.rs.
        .route("/api/v1/containers", post(containers::create))
        .route("/api/v1/containers/{id}", axum::routing::delete(containers::remove))
        .route("/api/v1/containers/{id}/spec", get(containers::spec))
        .route("/api/v1/containers/{id}/recreate", post(containers::recreate))
        .route("/api/v1/containers/{id}/rename", post(containers::rename))
        // Images
        .route("/api/v1/images", get(images::list))
        .route("/api/v1/images/pull", post(images::pull))
        .route("/api/v1/images/discovery", get(image_discovery::discover))
        .route("/api/v1/images/discovery/tags", get(image_discovery::tags))
        .route("/api/v1/images/prune", post(images::prune))
        .route("/api/v1/images/scans", get(scan::list))
        .route("/api/v1/images/scan", post(scan::start))
        .route(
            "/api/v1/images/updates",
            get(images::updates).post(images::check_updates),
        )
        .route("/api/v1/images/update", post(images::update))
        // Automatic updates
        .route("/api/v1/autoupdate", get(autoupdate::get).put(autoupdate::put))
        .route("/api/v1/autoupdate/run", post(autoupdate::run_now))
        .route("/api/v1/autoupdate/history", get(autoupdate::history))
        .route("/api/v1/autoupdate/release", post(autoupdate::release))
        .route("/api/v1/images/{id}", axum::routing::delete(images::remove))
        // Volumes and networks
        .route(
            "/api/v1/volumes",
            get(resources::volumes).post(resources::create_volume),
        )
        .route("/api/v1/volumes/prune", post(resources::prune_volumes))
        .route(
            "/api/v1/volumes/{name}",
            axum::routing::delete(resources::remove_volume),
        )
        .route(
            "/api/v1/networks",
            get(resources::networks).post(resources::create_network),
        )
        .route("/api/v1/networks/prune", post(resources::prune_networks))
        .route(
            "/api/v1/networks/{id}",
            axum::routing::delete(resources::remove_network),
        )
        .route("/api/v1/networks/{id}/connect", post(resources::connect))
        .route("/api/v1/networks/{id}/disconnect", post(resources::disconnect))
        // Stacks
        .route("/api/v1/stacks", get(stacks::list).post(stacks::create))
        .route(
            "/api/v1/stacks/{name}",
            get(stacks::get).put(stacks::save).delete(stacks::remove),
        )
        .route("/api/v1/stacks/{name}/live-summary", get(stacks::live_summary))
        .route(
            "/api/v1/stacks/{name}/container-logs/{id}",
            get(stacks::stack_container_logs),
        )
        .route("/api/v1/stacks/{name}/adopt", post(stacks::adopt))
        .route("/api/v1/stacks/{name}/{action}", post(stacks::action))
        .route("/api/v1/git/compose", post(git::preview))
        // Help for installing apps
        .route("/api/v1/apps/port", get(apps::free_port))
        .route("/api/v1/apps/folders", get(apps::folders))
        // Registries
        .route("/api/v1/registries", get(registries::list).post(registries::add))
        .route(
            "/api/v1/registries/{id}",
            axum::routing::put(registries::update).delete(registries::remove),
        )
}
