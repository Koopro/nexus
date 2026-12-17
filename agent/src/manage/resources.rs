//! Volumes, networks and disk usage.

use std::collections::HashMap;

use axum::{
    Json,
    extract::{Path, Query, State},
};
use bollard::{
    models::{
        EndpointSettings, Ipam, IpamConfig, NetworkConnectRequest, NetworkCreateRequest, NetworkDisconnectRequest,
        VolumeCreateRequest,
    },
    query_parameters::{
        DataUsageOptions, ListContainersOptions, ListNetworksOptions, ListVolumesOptions, PruneContainersOptions,
        PruneImagesOptions, PruneNetworksOptions, PruneVolumesOptions, RemoveVolumeOptions,
    },
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{docker, manage};
use crate::{
    AppState,
    error::{AppError, AppResult},
};

/// Names Docker accepts for volumes and networks.
fn valid_name(s: &str) -> bool {
    let mut chars = s.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphanumeric())
        && s.len() <= 128
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
}

fn container_name(names: Option<Vec<String>>) -> String {
    names
        .and_then(|n| n.into_iter().next())
        .map(|n| n.trim_start_matches('/').to_string())
        .unwrap_or_default()
}

/// What Docker uses on disk, and what a cleanup would free.
pub async fn usage(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let d = docker(&state)?;
    let df = d.df(None::<DataUsageOptions>).await?;
    let part = |count: Option<i64>, active: Option<i64>, size: Option<i64>, reclaim: Option<i64>| {
        json!({
            "count": count.unwrap_or(0),
            "active": active.unwrap_or(0),
            "size": size.unwrap_or(0),
            "reclaimable": reclaim.unwrap_or(0),
        })
    };
    let i = df.image_usage.unwrap_or_default();
    let c = df.container_usage.unwrap_or_default();
    let v = df.volume_usage.unwrap_or_default();
    let b = df.build_cache_usage.unwrap_or_default();
    Ok(Json(json!({
        "images": part(i.total_count, i.active_count, i.total_size, i.reclaimable),
        "containers": part(c.total_count, c.active_count, c.total_size, c.reclaimable),
        "volumes": part(v.total_count, v.active_count, v.total_size, v.reclaimable),
        "build_cache": part(b.total_count, b.active_count, b.total_size, b.reclaimable),
        "compose": super::compose::available().await,
    })))
}

#[derive(Deserialize, Default)]
pub struct PruneInput {
    #[serde(default)]
    containers: bool,
    #[serde(default)]
    images: bool,
    /// Unused tagged images too, not only dangling ones.
    #[serde(default)]
    all_images: bool,
    #[serde(default)]
    networks: bool,
    #[serde(default)]
    volumes: bool,
    #[serde(default)]
    build_cache: bool,
}

/// Like `docker system prune`, with each part chosen separately.
pub async fn prune(State(state): State<AppState>, Json(p): Json<PruneInput>) -> AppResult<Json<Value>> {
    let d = manage(&state)?;
    let mut reclaimed: i64 = 0;
    let mut removed = serde_json::Map::new();
    if p.containers {
        let r = d.prune_containers(None::<PruneContainersOptions>).await?;
        reclaimed += r.space_reclaimed.unwrap_or(0);
        removed.insert(
            "containers".into(),
            json!(r.containers_deleted.map(|v| v.len()).unwrap_or(0)),
        );
        state.docker_cache.invalidate_list().await;
    }
    if p.images || p.all_images {
        let mut filters = HashMap::new();
        filters.insert("dangling".to_string(), vec![(!p.all_images).to_string()]);
        let r = d
            .prune_images(Some(PruneImagesOptions { filters: Some(filters) }))
            .await?;
        reclaimed += r.space_reclaimed.unwrap_or(0);
        removed.insert("images".into(), json!(r.images_deleted.map(|v| v.len()).unwrap_or(0)));
    }
    if p.networks {
        let r = d.prune_networks(None::<PruneNetworksOptions>).await?;
        removed.insert(
            "networks".into(),
            json!(r.networks_deleted.map(|v| v.len()).unwrap_or(0)),
        );
    }
    if p.volumes {
        // Since Docker 23 plain prune only takes anonymous volumes; `all` takes named ones too.
        let mut filters = HashMap::new();
        filters.insert("all".to_string(), vec!["true".to_string()]);
        let r = d
            .prune_volumes(Some(PruneVolumesOptions { filters: Some(filters) }))
            .await?;
        reclaimed += r.space_reclaimed.unwrap_or(0);
        removed.insert("volumes".into(), json!(r.volumes_deleted.map(|v| v.len()).unwrap_or(0)));
    }
    if p.build_cache {
        let r = d
            .prune_build(None::<bollard::query_parameters::PruneBuildOptions>)
            .await?;
        reclaimed += r.space_reclaimed.unwrap_or(0);
    }
    tracing::info!(reclaimed, "docker cleanup");
    Ok(Json(json!({ "reclaimed": reclaimed, "removed": removed })))
}

// ---------------------------------------------------------------------------------------------
// Volumes

#[derive(Serialize)]
struct VolumeRow {
    name: String,
    driver: String,
    mountpoint: String,
    created: Option<String>,
    labels: HashMap<String, String>,
    containers: Vec<String>,
    compose_project: Option<String>,
    /// Bytes, when Docker has measured it (after a usage call).
    size: Option<i64>,
}

pub async fn volumes(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let d = docker(&state)?;
    let (vols, containers) = tokio::try_join!(
        d.list_volumes(None::<ListVolumesOptions>),
        d.list_containers(Some(ListContainersOptions {
            all: true,
            ..Default::default()
        })),
    )?;
    let mut users: HashMap<String, Vec<String>> = HashMap::new();
    for c in containers {
        let name = container_name(c.names);
        for m in c.mounts.unwrap_or_default() {
            if let Some(v) = m.name {
                users.entry(v).or_default().push(name.clone());
            }
        }
    }
    let mut rows: Vec<VolumeRow> = vols
        .volumes
        .unwrap_or_default()
        .into_iter()
        .map(|v| VolumeRow {
            containers: users.remove(&v.name).unwrap_or_default(),
            compose_project: v.labels.get("com.docker.compose.project").cloned(),
            size: v.usage_data.map(|u| u.size).filter(|s| *s >= 0),
            created: v.created_at.map(|c| c.to_string()),
            name: v.name,
            driver: v.driver,
            mountpoint: v.mountpoint,
            labels: v.labels,
        })
        .collect();
    rows.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(Json(json!(rows)))
}

#[derive(Deserialize)]
pub struct VolumeInput {
    name: String,
    driver: Option<String>,
    #[serde(default)]
    options: HashMap<String, String>,
}

pub async fn create_volume(State(state): State<AppState>, Json(v): Json<VolumeInput>) -> AppResult<Json<Value>> {
    let d = manage(&state)?;
    let name = v.name.trim();
    if !valid_name(name) {
        return Err(AppError::bad_request(
            "Use letters, digits, '.', '_' or '-' for the name",
        ));
    }
    let vol = d
        .create_volume(VolumeCreateRequest {
            name: Some(name.into()),
            driver: v.driver.filter(|d| !d.trim().is_empty()),
            driver_opts: (!v.options.is_empty()).then_some(v.options),
            ..Default::default()
        })
        .await?;
    Ok(Json(json!({ "name": vol.name })))
}

#[derive(Deserialize)]
pub struct ForceQuery {
    force: Option<bool>,
}

pub async fn remove_volume(
    State(state): State<AppState>,
    Path(name): Path<String>,
    Query(q): Query<ForceQuery>,
) -> AppResult<Json<Value>> {
    let d = manage(&state)?;
    d.remove_volume(
        &name,
        Some(RemoveVolumeOptions {
            force: q.force.unwrap_or(false),
        }),
    )
    .await?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn prune_volumes(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let d = manage(&state)?;
    let mut filters = HashMap::new();
    filters.insert("all".to_string(), vec!["true".to_string()]);
    let r = d
        .prune_volumes(Some(PruneVolumesOptions { filters: Some(filters) }))
        .await?;
    Ok(Json(json!({
        "removed": r.volumes_deleted.map(|v| v.len()).unwrap_or(0),
        "reclaimed": r.space_reclaimed.unwrap_or(0),
    })))
}

// ---------------------------------------------------------------------------------------------
// Networks

#[derive(Serialize)]
struct NetworkRow {
    id: String,
    name: String,
    driver: String,
    scope: String,
    internal: bool,
    attachable: bool,
    subnets: Vec<String>,
    gateways: Vec<String>,
    containers: Vec<String>,
    compose_project: Option<String>,
    /// bridge, host and none come with Docker and can't be removed.
    builtin: bool,
    created: Option<String>,
}

pub async fn networks(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let d = docker(&state)?;
    let (nets, containers) = tokio::try_join!(
        d.list_networks(None::<ListNetworksOptions>),
        d.list_containers(Some(ListContainersOptions {
            all: true,
            ..Default::default()
        })),
    )?;
    let mut users: HashMap<String, Vec<String>> = HashMap::new();
    for c in containers {
        let name = container_name(c.names);
        for (_, ep) in c.network_settings.and_then(|n| n.networks).unwrap_or_default() {
            if let Some(id) = ep.network_id {
                users.entry(id).or_default().push(name.clone());
            }
        }
    }
    let mut rows: Vec<NetworkRow> = nets
        .into_iter()
        .map(|n| {
            let name = n.name.unwrap_or_default();
            let id = n.id.unwrap_or_default();
            let cfg = n.ipam.and_then(|i| i.config).unwrap_or_default();
            let labels = n.labels.unwrap_or_default();
            NetworkRow {
                containers: users.remove(&id).unwrap_or_default(),
                builtin: matches!(name.as_str(), "bridge" | "host" | "none"),
                id,
                name,
                driver: n.driver.unwrap_or_default(),
                scope: n.scope.unwrap_or_default(),
                internal: n.internal.unwrap_or(false),
                attachable: n.attachable.unwrap_or(false),
                subnets: cfg.iter().filter_map(|c| c.subnet.clone()).collect(),
                gateways: cfg.iter().filter_map(|c| c.gateway.clone()).collect(),
                compose_project: labels.get("com.docker.compose.project").cloned(),
                created: n.created.map(|c| c.to_string()),
            }
        })
        .collect();
    rows.sort_by(|a, b| b.builtin.cmp(&a.builtin).then(a.name.cmp(&b.name)));
    Ok(Json(json!(rows)))
}

#[derive(Deserialize)]
pub struct NetworkInput {
    name: String,
    /// bridge (default), macvlan, ipvlan or overlay.
    driver: Option<String>,
    subnet: Option<String>,
    gateway: Option<String>,
    ip_range: Option<String>,
    /// Host interface for macvlan and ipvlan, e.g. eth0.
    parent: Option<String>,
    #[serde(default)]
    internal: bool,
    #[serde(default)]
    attachable: bool,
    #[serde(default)]
    ipv6: bool,
}

fn opt(s: Option<String>) -> Option<String> {
    s.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

pub async fn create_network(State(state): State<AppState>, Json(n): Json<NetworkInput>) -> AppResult<Json<Value>> {
    let d = manage(&state)?;
    let name = n.name.trim();
    if !valid_name(name) {
        return Err(AppError::bad_request(
            "Use letters, digits, '.', '_' or '-' for the name",
        ));
    }
    let driver = opt(n.driver).unwrap_or_else(|| "bridge".into());
    if !matches!(driver.as_str(), "bridge" | "macvlan" | "ipvlan" | "overlay") {
        return Err(AppError::bad_request(
            "driver must be bridge, macvlan, ipvlan or overlay",
        ));
    }
    let (subnet, gateway, ip_range) = (opt(n.subnet), opt(n.gateway), opt(n.ip_range));
    let ipam = (subnet.is_some() || gateway.is_some() || ip_range.is_some()).then(|| Ipam {
        config: Some(vec![IpamConfig {
            subnet,
            gateway,
            ip_range,
            ..Default::default()
        }]),
        ..Default::default()
    });
    let mut options = HashMap::new();
    if let Some(p) = opt(n.parent) {
        if !valid_name(&p) {
            return Err(AppError::bad_request("bad parent interface name"));
        }
        options.insert("parent".to_string(), p);
    }
    let res = d
        .create_network(NetworkCreateRequest {
            name: name.into(),
            driver: Some(driver),
            internal: Some(n.internal),
            attachable: Some(n.attachable),
            enable_ipv6: Some(n.ipv6),
            ipam,
            options: (!options.is_empty()).then_some(options),
            ..Default::default()
        })
        .await?;
    Ok(Json(json!({ "id": res.id })))
}

pub async fn remove_network(State(state): State<AppState>, Path(id): Path<String>) -> AppResult<Json<Value>> {
    let d = manage(&state)?;
    if matches!(id.as_str(), "bridge" | "host" | "none") {
        return Err(AppError::bad_request("Docker's built-in networks can't be removed"));
    }
    d.remove_network(&id).await?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn prune_networks(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let d = manage(&state)?;
    let r = d.prune_networks(None::<PruneNetworksOptions>).await?;
    Ok(Json(
        json!({ "removed": r.networks_deleted.map(|v| v.len()).unwrap_or(0) }),
    ))
}

#[derive(Deserialize)]
pub struct ConnectInput {
    container: String,
    /// Fixed address on this network, optional.
    ip: Option<String>,
    #[serde(default)]
    aliases: Vec<String>,
}

pub async fn connect(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(c): Json<ConnectInput>,
) -> AppResult<Json<Value>> {
    let d = manage(&state)?;
    let ip = opt(c.ip);
    d.connect_network(
        &id,
        NetworkConnectRequest {
            container: c.container,
            endpoint_config: Some(EndpointSettings {
                ipam_config: ip.map(|ip| bollard::models::EndpointIpamConfig {
                    ipv4_address: Some(ip),
                    ..Default::default()
                }),
                aliases: (!c.aliases.is_empty()).then_some(c.aliases),
                ..Default::default()
            }),
        },
    )
    .await?;
    state.docker_cache.invalidate_list().await;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct DisconnectInput {
    container: String,
    #[serde(default)]
    force: bool,
}

pub async fn disconnect(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(c): Json<DisconnectInput>,
) -> AppResult<Json<Value>> {
    let d = manage(&state)?;
    d.disconnect_network(
        &id,
        NetworkDisconnectRequest {
            container: c.container,
            force: Some(c.force),
        },
    )
    .await?;
    state.docker_cache.invalidate_list().await;
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_names() {
        assert!(valid_name("media_data"));
        assert!(valid_name("a.b-c"));
        assert!(!valid_name("-x"));
        assert!(!valid_name("../etc"));
        assert!(!valid_name(""));
    }
}
