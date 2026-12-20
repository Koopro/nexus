//! An on-demand, bounded view of Compose container summaries. Unlike an inspect call,
//! this never asks Docker for environment variables or reads a saved Compose or env file.

use std::{collections::BTreeMap, net::IpAddr, time::Duration};

use axum::{
    Json,
    extract::{Path, State},
};
use bollard::{models::ContainerSummary, query_parameters::ListContainersOptions};
use serde::Serialize;

use super::{Stored, checked_name, docker, valid_stack_name};
use crate::{
    AppState,
    error::{AppError, AppResult},
};

const MAX_CONTAINERS: usize = 32;
const MAX_BINDINGS: usize = 16;

#[derive(Debug, Serialize, PartialEq, Eq, PartialOrd, Ord)]
struct Binding {
    host_ip: IpAddr,
    published: u16,
    target: u16,
    protocol: &'static str,
}

#[derive(Debug, Serialize, PartialEq, Eq, PartialOrd, Ord)]
struct Volume {
    name: String,
    target: String,
    read_only: bool,
}

#[derive(Debug, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
enum Service {
    Running {
        image: Option<String>,
        ports: Option<Vec<Binding>>,
        volumes: Option<Vec<Volume>>,
    },
    NotRunning,
    Unknown,
}

#[derive(Debug, Serialize)]
pub struct Snapshot {
    project: String,
    // A null inventory never means there are no containers. It means the filter or list
    // did not give enough exact identity coverage to prove presence or absence.
    services: Option<BTreeMap<String, Service>>,
}

pub async fn live_summary(State(state): State<AppState>, Path(project): Path<String>) -> AppResult<Json<Snapshot>> {
    checked_name(&project)?;
    let d = docker(&state)?;
    let stored = Stored::new(&state, &project);
    if !stored.exists() {
        return Err(AppError::not_found("No saved Nexus stack"));
    }
    // This only checks file size; it does not read or return .env. A missing or unreadable
    // file is unknown, which also covers a stack modified since the panel loaded it.
    if !tokio::fs::metadata(stored.env())
        .await
        .is_ok_and(|m| m.is_file() && m.len() == 0)
    {
        return Ok(Json(Snapshot {
            project,
            services: None,
        }));
    }
    let opts = ListContainersOptions {
        all: true,
        limit: Some((MAX_CONTAINERS + 1) as i32),
        filters: Some([("label".into(), vec![format!("com.docker.compose.project={project}")])].into()),
        ..Default::default()
    };
    let containers = tokio::time::timeout(Duration::from_secs(3), d.list_containers(Some(opts)))
        .await
        .ok()
        .and_then(Result::ok)
        .ok_or_else(|| AppError::unavailable("Docker inventory is unavailable"))?;
    let services = project_services(&project, containers);
    Ok(Json(Snapshot { project, services }))
}

fn project_services(project: &str, rows: Vec<ContainerSummary>) -> Option<BTreeMap<String, Service>> {
    if rows.len() > MAX_CONTAINERS {
        return None;
    }
    let mut services = BTreeMap::new();
    for row in rows {
        let labels = row.labels.as_ref()?;
        if labels.get("com.docker.compose.project")?.as_str() != project {
            return None;
        }
        let one_off = labels.get("com.docker.compose.oneoff")?;
        if one_off.eq_ignore_ascii_case("true") {
            continue;
        }
        if !one_off.eq_ignore_ascii_case("false") {
            return None;
        }
        let name = labels.get("com.docker.compose.service")?;
        if !valid_stack_name(name) {
            return None;
        }
        // The visual plan has one replica per service. Do not select one arbitrarily
        // when identical labels are attached to a second container, even a stopped one.
        if let Some(prior) = services.get_mut(name) {
            *prior = Service::Unknown;
            continue;
        }
        let value = match row.state.map(|s| s.to_string()).as_deref() {
            Some("running") => Service::Running {
                image: row.image.as_deref().and_then(image_reference),
                ports: bindings(project, &row),
                volumes: volumes(project, &row),
            },
            Some("created" | "exited" | "dead") => Service::NotRunning,
            _ => Service::Unknown,
        };
        services.insert(name.clone(), value);
    }
    Some(services)
}

fn image_reference(s: &str) -> Option<String> {
    // untagging can leave Docker reporting an image ID rather than the configured ref.
    if s.is_empty()
        || s.len() > 255
        || s.starts_with("sha256:")
        || (s.len() >= 12 && s.bytes().all(|c| c.is_ascii_hexdigit()))
        || !s.bytes().all(|c| c.is_ascii_alphanumeric() || b"./_:-@".contains(&c))
    {
        return None;
    }
    if let Some((name, digest)) = s.split_once('@')
        && (name.is_empty()
            || !digest
                .strip_prefix("sha256:")
                .is_some_and(|d| d.len() == 64 && d.bytes().all(|c| c.is_ascii_hexdigit())))
    {
        return None;
    }
    Some(s.to_owned())
}

fn bindings(project: &str, row: &ContainerSummary) -> Option<Vec<Binding>> {
    let network = row.host_config.as_ref()?.network_mode.as_deref()?;
    // In particular, host/container networks don't have comparable publish semantics.
    if !project_name(network, project) {
        return None;
    }
    let ports = row.ports.as_ref()?;
    if ports.len() > MAX_BINDINGS {
        return None;
    }
    let mut result = Vec::new();
    for p in ports {
        let Some(published) = p.public_port else {
            // Merely exposed by the image (not published on the host).
            continue;
        };
        let host_ip = p.ip.as_deref()?.parse().ok()?;
        let protocol = match p.typ?.as_ref() {
            "tcp" => "tcp",
            "udp" => "udp",
            _ => return None,
        };
        if published == 0 || p.private_port == 0 {
            return None;
        }
        result.push(Binding {
            host_ip,
            published,
            target: p.private_port,
            protocol,
        });
    }
    result.sort_unstable();
    result.dedup();
    Some(result)
}

fn volumes(project: &str, row: &ContainerSummary) -> Option<Vec<Volume>> {
    let mounts = row.mounts.as_ref()?;
    if mounts.len() > MAX_BINDINGS {
        return None;
    }
    let mut result = Vec::new();
    for mount in mounts {
        // Never serialize the filesystem Source or details of external/anonymous volumes,
        // bind mounts, tmpfs or Swarm mounts; they do not belong to the supported subset.
        if mount.typ.as_deref()? != "volume" {
            return None;
        }
        let name = mount.name.as_deref()?;
        let target = mount.destination.as_deref()?;
        if !project_name(name, project) || !valid_target(target) {
            return None;
        }
        result.push(Volume {
            name: name.to_owned(),
            target: target.to_owned(),
            read_only: !mount.rw?,
        });
    }
    result.sort_unstable();
    result.dedup();
    Some(result)
}

fn valid_target(s: &str) -> bool {
    s.len() <= 255
        && s.strip_prefix('/').is_some_and(|path| {
            path.split('/').all(|segment| {
                !matches!(segment, "" | "." | "..")
                    && segment
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
            })
        })
}

fn project_name(s: &str, project: &str) -> bool {
    s.strip_prefix(project)
        .and_then(|s| s.strip_prefix('_'))
        .is_some_and(valid_stack_name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn row(project: &str, service: &str) -> Value {
        json!({
            "State": "running",
            "Image": "jellyfin/jellyfin:10.11.0",
            "Command": "sensitive-command",
            "HostConfig": {"NetworkMode": "media_default", "Annotations": {"private": "sensitive-annotation"}},
            "Labels": {
                "com.docker.compose.project": project,
                "com.docker.compose.service": service,
                "com.docker.compose.oneoff": "False",
                "private-label": "sensitive-label"
            },
            "Ports": [
                {"PrivatePort": 8920, "Type": "tcp"},
                {"IP": "127.0.0.1", "PublicPort": 8096, "PrivatePort": 8096, "Type": "tcp"}
            ],
            "Mounts": [
                {"Type": "volume", "Name": "media_cache", "Destination": "/cache", "Source": "/private/sensitive-volume-path", "RW": false}
            ],
            "Config": {"Env": ["TOKEN=sensitive-env"]}
        })
    }

    fn result(rows: Vec<Value>) -> Value {
        serde_json::to_value(project_services(
            "media",
            rows.into_iter().map(|r| serde_json::from_value(r).unwrap()).collect(),
        ))
        .unwrap()
    }

    #[test]
    fn exact_safe_fields_only() {
        let f = result(vec![row("media", "jellyfin")]);
        assert_eq!(
            f,
            json!({"jellyfin": {
                "state": "running",
                "image": "jellyfin/jellyfin:10.11.0",
                "ports": [{"host_ip":"127.0.0.1","published":8096,"target":8096,"protocol":"tcp"}],
                "volumes": [{"name":"media_cache","target":"/cache","read_only":true}]
            }})
        );
        assert!(!f.to_string().contains("sensitive"));
    }

    #[test]
    fn uncertain_identity_or_incomplete_inventory_never_equals_empty() {
        assert_eq!(result(vec![]), json!({}));
        assert_eq!(result(vec![row("media-other", "jellyfin")]), Value::Null);
        let mut no_service = row("media", "jellyfin");
        no_service["Labels"]
            .as_object_mut()
            .unwrap()
            .remove("com.docker.compose.service");
        assert_eq!(result(vec![no_service]), Value::Null);
        let mut no_oneoff = row("media", "jellyfin");
        no_oneoff["Labels"]
            .as_object_mut()
            .unwrap()
            .remove("com.docker.compose.oneoff");
        assert_eq!(result(vec![no_oneoff]), Value::Null);
        assert_eq!(result(vec![row("media", "jellyfin"); MAX_CONTAINERS + 1]), Value::Null);
    }

    #[test]
    fn one_off_is_ignored_duplicates_are_unknown_and_stops_are_visible() {
        let live = row("media", "jellyfin");
        let mut one_off = live.clone();
        one_off["Labels"]["com.docker.compose.oneoff"] = json!("True");
        assert_eq!(
            result(vec![one_off, live.clone()])["jellyfin"]["state"],
            json!("running")
        );
        assert_eq!(
            result(vec![live.clone(), live.clone()])["jellyfin"]["state"],
            json!("unknown")
        );
        let mut stopped = live;
        stopped["State"] = json!("exited");
        assert_eq!(result(vec![stopped])["jellyfin"]["state"], json!("not_running"));
    }

    #[test]
    fn incomplete_or_unsupported_fields_are_null_and_not_replaced_with_defaults() {
        let mut partial = row("media", "jellyfin");
        partial["Image"] = json!(format!("sha256:{}", "a".repeat(64)));
        partial["Ports"][1].as_object_mut().unwrap().remove("IP");
        partial["Mounts"][0]["Type"] = json!("bind");
        partial["Mounts"][0]["Source"] = json!("/do-not-show");
        assert_eq!(
            result(vec![partial]),
            json!({"jellyfin": {
                "state": "running", "image": null, "ports": null, "volumes": null
            }})
        );
        let mut host = row("media", "jellyfin");
        host["HostConfig"]["NetworkMode"] = json!("host");
        assert_eq!(result(vec![host])["jellyfin"]["ports"], Value::Null);
        let mut external = row("media", "jellyfin");
        external["Mounts"][0]["Name"] = json!("media2_cache");
        assert_eq!(result(vec![external])["jellyfin"]["volumes"], Value::Null);
    }
}
