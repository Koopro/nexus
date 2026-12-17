//! Creating, editing, duplicating and removing containers.
//!
//! Editing a container means recreating it, as Docker can't change most settings in place.
//! The panel edits a `Spec`: the settings someone actually chose, without what the image
//! brings along. Everything the spec doesn't cover (devices, capabilities, log driver,
//! healthcheck, ...) is carried over from the old container untouched.

use std::collections::BTreeMap;

use axum::{
    Json,
    extract::{Path, Query, State},
};
use bollard::{
    Docker,
    models::{ContainerCreateBody, EndpointSettings, NetworkConnectRequest},
    query_parameters::{
        CreateContainerOptions, RemoveContainerOptions, RenameContainerOptions, StartContainerOptions,
        StopContainerOptions,
    },
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::{JobLog, docker, images, jobs, manage};
use crate::{
    AppState,
    error::{AppError, AppResult},
};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PortSpec {
    /// Host address to listen on; empty for all.
    pub host_ip: String,
    /// Host port or range; empty lets Docker pick one.
    pub host: String,
    pub container: String,
    /// tcp, udp or sctp.
    pub protocol: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MountSpec {
    /// A volume name, or an absolute host path for a bind mount.
    pub source: String,
    pub target: String,
    pub read_only: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Spec {
    pub name: String,
    pub image: String,
    /// Command as typed, split like a shell would. Empty runs the image's default.
    pub command: String,
    /// `KEY=value` lines.
    pub env: Vec<String>,
    pub ports: Vec<PortSpec>,
    pub mounts: Vec<MountSpec>,
    /// no, always, unless-stopped or on-failure.
    pub restart: String,
    /// Network the container joins first: bridge, host, none, a network name, or
    /// container:<name>. Empty means bridge.
    pub network: String,
    pub extra_networks: Vec<String>,
    pub labels: BTreeMap<String, String>,
    /// Memory limit in MiB, 0 for none.
    pub memory_mb: u64,
    /// CPU limit in cores, 0 for none.
    pub cpus: f64,
    pub privileged: bool,
    pub hostname: String,
    pub user: String,
}

// ---------------------------------------------------------------------------------------------
// Command lines

/// Splits a command line like a POSIX shell would, without expansions.
pub fn split_command(s: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_word = false;
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        match c {
            '\'' => {
                in_word = true;
                loop {
                    match chars.next() {
                        Some('\'') => break,
                        Some(c) => cur.push(c),
                        None => return Err("unclosed ' in command".into()),
                    }
                }
            }
            '"' => {
                in_word = true;
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') => match chars.next() {
                            Some(c @ ('"' | '\\' | '$' | '`')) => cur.push(c),
                            Some(c) => {
                                cur.push('\\');
                                cur.push(c)
                            }
                            None => return Err("unclosed \" in command".into()),
                        },
                        Some(c) => cur.push(c),
                        None => return Err("unclosed \" in command".into()),
                    }
                }
            }
            '\\' => {
                in_word = true;
                if let Some(c) = chars.next() {
                    cur.push(c);
                }
            }
            c if c.is_whitespace() => {
                if in_word {
                    out.push(std::mem::take(&mut cur));
                    in_word = false;
                }
            }
            c => {
                in_word = true;
                cur.push(c);
            }
        }
    }
    if in_word {
        out.push(cur);
    }
    Ok(out)
}

/// Joins arguments into a line that `split_command` turns back into the same arguments.
pub fn join_command(args: &[String]) -> String {
    args.iter()
        .map(|a| {
            if !a.is_empty() && a.chars().all(|c| c.is_ascii_alphanumeric() || "-_./:=@,+%".contains(c)) {
                a.clone()
            } else {
                format!("'{}'", a.replace('\'', "'\\''"))
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

// ---------------------------------------------------------------------------------------------
// Validation

fn valid_container_name(s: &str) -> bool {
    let mut chars = s.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphanumeric())
        && s.len() <= 128
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
}

fn valid_port(p: &str, allow_empty: bool) -> bool {
    if p.is_empty() {
        return allow_empty;
    }
    let ok = |n: &str| n.parse::<u16>().is_ok_and(|n| n > 0);
    match p.split_once('-') {
        Some((a, b)) => ok(a) && ok(b),
        None => ok(p),
    }
}

impl Spec {
    fn check(&mut self) -> Result<(), String> {
        self.name = self.name.trim().trim_start_matches('/').to_string();
        self.image = self.image.trim().to_string();
        if !self.name.is_empty() && !valid_container_name(&self.name) {
            return Err("Name: use letters, digits, '.', '_' or '-', starting with a letter or digit".into());
        }
        if !images::valid_reference(&self.image) {
            return Err("Image: enter an image like nginx:latest or ghcr.io/owner/app:1.2".into());
        }
        split_command(&self.command)?;
        self.env.retain(|e| !e.trim().is_empty());
        for e in &self.env {
            let key = e.split_once('=').map(|(k, _)| k).unwrap_or(e);
            if key.is_empty() || key.contains(char::is_whitespace) || e.contains('\0') {
                return Err(format!("Environment: '{e}' should look like KEY=value"));
            }
        }
        self.ports
            .retain(|p| !(p.host.trim().is_empty() && p.container.trim().is_empty()));
        for p in &mut self.ports {
            p.host = p.host.trim().into();
            p.container = p.container.trim().into();
            p.host_ip = p.host_ip.trim().into();
            if p.protocol.is_empty() {
                p.protocol = "tcp".into();
            }
            if !valid_port(&p.container, false) || !valid_port(&p.host, true) {
                return Err(format!(
                    "Ports: '{}:{}' needs port numbers from 1 to 65535",
                    p.host, p.container
                ));
            }
            if !matches!(p.protocol.as_str(), "tcp" | "udp" | "sctp") {
                return Err("Ports: protocol must be tcp, udp or sctp".into());
            }
            if !p.host_ip.is_empty() && p.host_ip.parse::<std::net::IpAddr>().is_err() {
                return Err(format!("Ports: '{}' is not an IP address", p.host_ip));
            }
        }
        self.mounts
            .retain(|m| !(m.source.trim().is_empty() && m.target.trim().is_empty()));
        for m in &mut self.mounts {
            m.source = m.source.trim().into();
            m.target = m.target.trim().into();
            if !m.target.starts_with('/') {
                return Err(format!(
                    "Volumes: the path in the container '{}' must start with /",
                    m.target
                ));
            }
            if m.source.is_empty() || m.source.contains(':') || m.target.contains(':') {
                return Err("Volumes: enter a volume name or host path, without ':'".into());
            }
            if !m.source.starts_with('/') && !valid_container_name(&m.source) {
                return Err(format!(
                    "Volumes: '{}' is neither an absolute path nor a volume name",
                    m.source
                ));
            }
        }
        if self.restart.is_empty() {
            self.restart = "no".into();
        }
        if !matches!(self.restart.as_str(), "no" | "always" | "unless-stopped" | "on-failure") {
            return Err("Restart policy must be no, always, unless-stopped or on-failure".into());
        }
        self.network = self.network.trim().into();
        self.extra_networks
            .retain(|n| !n.trim().is_empty() && *n != self.network);
        if self.network.starts_with("container:") || matches!(self.network.as_str(), "host" | "none") {
            if !self.extra_networks.is_empty() {
                return Err(format!(
                    "A container on the '{}' network can't join others",
                    self.network
                ));
            }
            if self.network != "none" && !self.ports.is_empty() && self.network == "host" {
                // Docker ignores published ports with host networking; drop them quietly.
                self.ports.clear();
            }
        }
        if !self.cpus.is_finite() || self.cpus < 0.0 || self.cpus > 1024.0 {
            return Err("CPU limit must be a number of cores".into());
        }
        self.labels.retain(|k, _| !k.trim().is_empty());
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------
// Spec <-> Docker

fn str_vec(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|a| a.iter().filter_map(|s| s.as_str().map(String::from)).collect())
        .unwrap_or_default()
}

/// The editable settings of a container, leaving out what comes from its image.
pub fn spec_from(inspect: &Value, image_cfg: &Value) -> Spec {
    let cfg = &inspect["Config"];
    let host = &inspect["HostConfig"];
    let id = inspect["Id"].as_str().unwrap_or("");

    let image_env = str_vec(&image_cfg["Env"]);
    let env = str_vec(&cfg["Env"])
        .into_iter()
        .filter(|e| !image_env.contains(e))
        .collect();

    let cmd = str_vec(&cfg["Cmd"]);
    let command = if cmd == str_vec(&image_cfg["Cmd"]) {
        String::new()
    } else {
        join_command(&cmd)
    };

    let image_labels = image_cfg["Labels"].as_object().cloned().unwrap_or_default();
    let labels = cfg["Labels"]
        .as_object()
        .map(|m| {
            m.iter()
                .filter(|(k, v)| image_labels.get(*k) != Some(v))
                .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string())))
                .collect()
        })
        .unwrap_or_default();

    let mut ports = Vec::new();
    if let Some(map) = host["PortBindings"].as_object() {
        for (key, binds) in map {
            let (port, proto) = key.split_once('/').unwrap_or((key, "tcp"));
            for b in binds.as_array().into_iter().flatten() {
                ports.push(PortSpec {
                    host_ip: b["HostIp"].as_str().unwrap_or("").into(),
                    host: b["HostPort"].as_str().unwrap_or("").into(),
                    container: port.into(),
                    protocol: proto.into(),
                });
            }
        }
    }
    ports.sort_by(|a, b| {
        let n = |p: &PortSpec| {
            p.container
                .split('-')
                .next()
                .and_then(|x| x.parse::<u32>().ok())
                .unwrap_or(0)
        };
        n(a).cmp(&n(b)).then(a.protocol.cmp(&b.protocol))
    });

    let mounts = inspect["Mounts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| {
            let source = match m["Type"].as_str()? {
                "bind" => m["Source"].as_str()?,
                "volume" => m["Name"].as_str()?,
                _ => return None,
            };
            Some(MountSpec {
                source: source.into(),
                target: m["Destination"].as_str()?.into(),
                read_only: m["RW"].as_bool() == Some(false),
            })
        })
        .collect();

    let mode = host["NetworkMode"].as_str().unwrap_or("bridge");
    let network = if mode == "default" {
        "bridge".to_string()
    } else {
        mode.to_string()
    };
    let mut extra_networks: Vec<String> = inspect["NetworkSettings"]["Networks"]
        .as_object()
        .map(|m| m.keys().filter(|k| **k != network).cloned().collect())
        .unwrap_or_default();
    extra_networks.sort();

    let hostname = cfg["Hostname"].as_str().unwrap_or("");
    let user = cfg["User"].as_str().unwrap_or("");

    Spec {
        name: inspect["Name"].as_str().unwrap_or("").trim_start_matches('/').into(),
        image: cfg["Image"].as_str().unwrap_or("").into(),
        command,
        env,
        ports,
        mounts,
        restart: host["RestartPolicy"]["Name"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or("no")
            .into(),
        network,
        extra_networks,
        labels,
        memory_mb: host["Memory"].as_u64().unwrap_or(0) / (1024 * 1024),
        cpus: host["NanoCpus"].as_f64().unwrap_or(0.0) / 1e9,
        privileged: host["Privileged"].as_bool().unwrap_or(false),
        hostname: if !id.is_empty() && id.starts_with(hostname) {
            String::new()
        } else {
            hostname.into()
        },
        user: if Some(user) == image_cfg["User"].as_str() {
            String::new()
        } else {
            user.into()
        },
    }
}

/// Endpoint settings worth keeping when a container is recreated: static addresses, aliases,
/// links. Everything Docker assigns at start is left out.
fn reusable_endpoint(ep: &Value, old_id: &str) -> Value {
    let mut out = Map::new();
    for key in ["IPAMConfig", "Links", "DriverOpts", "GwPriority"] {
        if !ep[key].is_null() {
            out.insert(key.into(), ep[key].clone());
        }
    }
    let short = &old_id[..old_id.len().min(12)];
    let aliases: Vec<Value> = ep["Aliases"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|a| a.as_str().is_some_and(|a| !a.is_empty() && a != short))
        .cloned()
        .collect();
    if !aliases.is_empty() {
        out.insert("Aliases".into(), Value::Array(aliases));
    }
    Value::Object(out)
}

/// Builds the create request: the old container's settings (if any) with the spec applied.
fn create_body(
    spec: &Spec,
    old: Option<&Value>,
    old_image_cfg: &Value,
) -> anyhow::Result<(ContainerCreateBody, Vec<(String, Value)>)> {
    let mut cfg = old.map(|o| o["Config"].clone()).unwrap_or_else(|| json!({}));
    let mut host = old.map(|o| o["HostConfig"].clone()).unwrap_or_else(|| json!({}));
    let old_id = old.and_then(|o| o["Id"].as_str()).unwrap_or("");

    // Settings that only came from the old image must not stick to the new one.
    for key in [
        "Entrypoint",
        "WorkingDir",
        "Volumes",
        "Healthcheck",
        "StopSignal",
        "ExposedPorts",
        "Shell",
        "OnBuild",
    ] {
        if !cfg[key].is_null() && cfg[key] == old_image_cfg[key] {
            cfg[key] = Value::Null;
        }
    }
    if let Some(obj) = cfg.as_object_mut() {
        obj.remove("MacAddress");
    }

    cfg["Image"] = json!(spec.image);
    cfg["Env"] = json!(spec.env);
    cfg["Cmd"] = if spec.command.trim().is_empty() {
        Value::Null
    } else {
        json!(split_command(&spec.command).map_err(anyhow::Error::msg)?)
    };
    cfg["Labels"] = json!(spec.labels);
    cfg["Hostname"] = if spec.hostname.is_empty() {
        Value::Null
    } else {
        json!(spec.hostname)
    };
    cfg["User"] = if spec.user.is_empty() {
        Value::Null
    } else {
        json!(spec.user)
    };

    // Ports
    let mut bindings: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for p in &spec.ports {
        bindings
            .entry(format!("{}/{}", p.container, p.protocol))
            .or_default()
            .push(json!({ "HostIp": p.host_ip, "HostPort": p.host }));
    }
    let mut exposed: Vec<String> = cfg["ExposedPorts"]
        .as_object()
        .map(|m| m.keys().cloned().collect())
        .or_else(|| {
            cfg["ExposedPorts"]
                .as_array()
                .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
        })
        .unwrap_or_default();
    for k in bindings.keys() {
        if !exposed.contains(k) {
            exposed.push(k.clone());
        }
    }
    cfg["ExposedPorts"] = if exposed.is_empty() {
        Value::Null
    } else {
        Value::Object(exposed.into_iter().map(|k| (k, json!({}))).collect())
    };
    host["PortBindings"] = json!(bindings);

    // Volumes: everything becomes a bind string; other mount types (tmpfs) stay as they were.
    host["Binds"] = json!(
        spec.mounts
            .iter()
            .map(|m| format!("{}:{}{}", m.source, m.target, if m.read_only { ":ro" } else { "" }))
            .collect::<Vec<_>>()
    );
    let kept_mounts: Vec<Value> = host["Mounts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| !matches!(m["Type"].as_str(), Some("bind" | "volume")))
        .cloned()
        .collect();
    host["Mounts"] = if kept_mounts.is_empty() {
        Value::Null
    } else {
        Value::Array(kept_mounts)
    };

    host["RestartPolicy"] =
        json!({ "Name": spec.restart, "MaximumRetryCount": if spec.restart == "on-failure" { 5 } else { 0 } });
    let memory = spec.memory_mb * 1024 * 1024;
    // A swap limit only means something next to the memory limit it was set with.
    if host["Memory"].as_u64().unwrap_or(0) != memory {
        host["MemorySwap"] = Value::Null;
    }
    host["Memory"] = json!(memory);
    if spec.cpus > 0.0 {
        // Docker refuses NanoCpus next to the older quota/period pair.
        host["CpuQuota"] = Value::Null;
        host["CpuPeriod"] = Value::Null;
    }
    host["NanoCpus"] = json!((spec.cpus * 1e9) as i64);
    host["Privileged"] = json!(spec.privileged);
    let network = if spec.network.is_empty() {
        "bridge"
    } else {
        spec.network.as_str()
    };
    host["NetworkMode"] = json!(network);

    // Networks: the first one at create, the rest connected before start.
    let old_eps = old
        .map(|o| o["NetworkSettings"]["Networks"].clone())
        .unwrap_or(Value::Null);
    let endpoint = |name: &str| reusable_endpoint(&old_eps[name], old_id);
    let mut networking = json!({});
    let attachable = !network.starts_with("container:") && !matches!(network, "host" | "none");
    if attachable {
        networking = json!({ "EndpointsConfig": { network: endpoint(network) } });
    }
    let extras = spec.extra_networks.iter().map(|n| (n.clone(), endpoint(n))).collect();

    let mut body = cfg;
    body["HostConfig"] = host;
    body["NetworkingConfig"] = networking;
    strip_nulls(&mut body);
    let body: ContainerCreateBody = serde_json::from_value(body)?;
    Ok((body, extras))
}

fn strip_nulls(v: &mut Value) {
    if let Value::Object(m) = v {
        m.retain(|_, v| !v.is_null());
        for v in m.values_mut() {
            strip_nulls(v);
        }
    }
}

async fn image_config(d: &Docker, image: &str) -> Value {
    match d
        .inspect_image(image, None::<bollard::query_parameters::InspectImageOptions>)
        .await
    {
        Ok(i) => serde_json::to_value(i.config).unwrap_or(Value::Null),
        Err(_) => Value::Null,
    }
}

async fn inspect_value(d: &Docker, id: &str) -> AppResult<Value> {
    let info = d.inspect_container(id, None).await?;
    Ok(serde_json::to_value(info).map_err(anyhow::Error::from)?)
}

// ---------------------------------------------------------------------------------------------
// Handlers

pub async fn spec(State(state): State<AppState>, Path(id): Path<String>) -> AppResult<Json<Value>> {
    let d = docker(&state)?;
    let inspect = inspect_value(d, &id).await?;
    // The image the container runs, by id: its tag may point at a newer image by now.
    let image_cfg = image_config(d, inspect["Image"].as_str().unwrap_or("")).await;
    let spec = spec_from(&inspect, &image_cfg);
    let labels = &inspect["Config"]["Labels"];
    Ok(Json(json!({
        "spec": spec,
        "compose_project": labels["com.docker.compose.project"],
        "compose_service": labels["com.docker.compose.service"],
    })))
}

#[derive(Deserialize)]
pub struct CreateInput {
    spec: Spec,
    /// Pull the image even if it is already here.
    #[serde(default)]
    pull: bool,
    #[serde(default = "yes")]
    start: bool,
}

fn yes() -> bool {
    true
}

pub async fn create(State(state): State<AppState>, Json(mut input): Json<CreateInput>) -> AppResult<Json<Value>> {
    let d = manage(&state)?.clone();
    input.spec.check().map_err(AppError::bad_request)?;
    let spec = input.spec;
    let title = format!("Create {}", if spec.name.is_empty() { &spec.image } else { &spec.name });
    let target = format!("container:{}", spec.name);
    let st = state.clone();
    let id = state.manage.jobs.spawn("create", title, target, move |log| async move {
        if input.pull
            || d.inspect_image(&spec.image, None::<bollard::query_parameters::InspectImageOptions>)
                .await
                .is_err()
        {
            images::pull_image(&st, &d, &spec.image, &log).await?;
        }
        let (body, extras) = create_body(&spec, None, &Value::Null)?;
        let created = d
            .create_container(
                Some(CreateContainerOptions {
                    name: (!spec.name.is_empty()).then(|| spec.name.clone()),
                    ..Default::default()
                }),
                body,
            )
            .await
            .map_err(|e| anyhow::anyhow!(AppError::from(e).1))?;
        log.line(format!("Created {}", &created.id[..12.min(created.id.len())]));
        for w in created.warnings {
            log.line(format!("  warning: {w}"));
        }
        if let Err(e) = connect_extras(&d, &created.id, extras, &log).await {
            let _ = d
                .remove_container(
                    &created.id,
                    Some(RemoveContainerOptions {
                        force: true,
                        ..Default::default()
                    }),
                )
                .await;
            return Err(e);
        }
        if input.start {
            d.start_container(&created.id, None::<StartContainerOptions>)
                .await
                .map_err(|e| anyhow::anyhow!("created, but it didn't start: {}", AppError::from(e).1))?;
            log.line("Started");
        }
        st.docker_cache.invalidate_list().await;
        Ok(Some(json!({ "id": created.id })))
    });
    Ok(jobs::started(id))
}

async fn connect_extras(d: &Docker, id: &str, extras: Vec<(String, Value)>, log: &JobLog) -> anyhow::Result<()> {
    for (net, ep) in extras {
        let endpoint: EndpointSettings = serde_json::from_value(ep).unwrap_or_default();
        d.connect_network(
            &net,
            NetworkConnectRequest {
                container: id.into(),
                endpoint_config: Some(endpoint),
            },
        )
        .await
        .map_err(|e| anyhow::anyhow!("joining network {net}: {}", AppError::from(e).1))?;
        log.line(format!("Joined network {net}"));
    }
    Ok(())
}

#[derive(Deserialize, Default)]
pub struct RecreateInput {
    /// New settings. Left out, the container is recreated as it is, on a fresh pull.
    spec: Option<Spec>,
    #[serde(default)]
    pull: bool,
}

pub async fn recreate(
    State(state): State<AppState>,
    Path(id): Path<String>,
    body: Option<Json<RecreateInput>>,
) -> AppResult<Json<Value>> {
    let d = manage(&state)?.clone();
    let mut input = body.map(|b| b.0).unwrap_or_default();
    if let Some(s) = input.spec.as_mut() {
        s.check().map_err(AppError::bad_request)?;
    }
    let inspect = inspect_value(&d, &id).await?;
    let name = inspect["Name"]
        .as_str()
        .unwrap_or(&id)
        .trim_start_matches('/')
        .to_string();
    let target = format!("container:{name}");
    if let Some(job) = state.manage.jobs.running_for(&target) {
        return Ok(jobs::started(job));
    }
    let title = if input.spec.is_some() {
        format!("Apply changes to {name}")
    } else {
        format!("Recreate {name}")
    };
    let st = state.clone();
    let job = state
        .manage
        .jobs
        .spawn("recreate", title, target, move |log| async move {
            // A pull without a spec means "update": the image name may have moved on.
            let pull = input.pull || input.spec.is_none();
            let new_id = recreate_with(&st, &d, &id, input.spec, pull, &log).await?;
            Ok(Some(json!({ "id": new_id })))
        });
    Ok(jobs::started(job))
}

/// Replaces a container with one made from `spec` (or its current settings). The old one is
/// kept, renamed and stopped, until the new one has started, and comes back if anything fails.
pub async fn recreate_with(
    state: &AppState,
    d: &Docker,
    id: &str,
    spec: Option<Spec>,
    pull: bool,
    log: &JobLog,
) -> anyhow::Result<String> {
    let err = |e: bollard::errors::Error| anyhow::anyhow!(AppError::from(e).1);
    let old = inspect_value(d, id).await.map_err(|e| anyhow::anyhow!(e.1))?;
    let old_id = old["Id"].as_str().unwrap_or(id).to_string();
    if own_container_id().as_deref() == Some(old_id.as_str()) {
        anyhow::bail!(
            "This is the container Nexus itself runs in; replacing it would stop this task halfway. \
             Update it from the host with docker compose pull && docker compose up -d"
        );
    }
    let old_name = old["Name"].as_str().unwrap_or("").trim_start_matches('/').to_string();
    let old_image_cfg = image_config(d, old["Image"].as_str().unwrap_or("")).await;
    let mut spec = spec.unwrap_or_else(|| spec_from(&old, &old_image_cfg));
    if spec.name.is_empty() {
        spec.name = old_name.clone();
    }
    let was_running = old["State"]["Running"].as_bool().unwrap_or(false);

    if pull
        || d.inspect_image(&spec.image, None::<bollard::query_parameters::InspectImageOptions>)
            .await
            .is_err()
    {
        images::pull_image(state, d, &spec.image, log).await?;
    }
    let (body, extras) = create_body(&spec, Some(&old), &old_image_cfg)?;

    // Move the old container out of the way, keeping it to roll back to.
    let parked = format!("{old_name}-nexus-old");
    let _ = d
        .remove_container(
            &parked,
            Some(RemoveContainerOptions {
                force: true,
                ..Default::default()
            }),
        )
        .await;
    d.rename_container(&old_id, RenameContainerOptions { name: parked.clone() })
        .await
        .map_err(err)?;
    if was_running {
        log.line(format!("Stopping {old_name}"));
        if let Err(e) = d
            .stop_container(
                &old_id,
                Some(StopContainerOptions {
                    t: Some(20),
                    signal: None,
                }),
            )
            .await
        {
            let _ = d
                .rename_container(&old_id, RenameContainerOptions { name: old_name.clone() })
                .await;
            return Err(err(e));
        }
    }

    let (old_id_ref, old_name_ref) = (&old_id, &old_name);
    let rollback = move |reason: anyhow::Error| async move {
        log.line(format!("Failed: {reason:#}. Bringing the old container back."));
        let _ = d
            .rename_container(
                old_id_ref,
                RenameContainerOptions {
                    name: old_name_ref.clone(),
                },
            )
            .await;
        if was_running {
            let _ = d.start_container(old_id_ref, None::<StartContainerOptions>).await;
        }
        state.docker_cache.invalidate_list().await;
        reason
    };

    log.line(format!("Creating {} from {}", spec.name, spec.image));
    let created = match d
        .create_container(
            Some(CreateContainerOptions {
                name: Some(spec.name.clone()),
                ..Default::default()
            }),
            body,
        )
        .await
    {
        Ok(c) => c,
        Err(e) => return Err(rollback(err(e)).await),
    };
    let new_id = created.id.clone();
    let remove_new = || async {
        let _ = d
            .remove_container(
                &new_id,
                Some(RemoveContainerOptions {
                    force: true,
                    ..Default::default()
                }),
            )
            .await;
    };
    if let Err(e) = connect_extras(d, &new_id, extras, log).await {
        remove_new().await;
        return Err(rollback(e).await);
    }
    if was_running {
        if let Err(e) = d.start_container(&new_id, None::<StartContainerOptions>).await {
            remove_new().await;
            return Err(rollback(err(e)).await);
        }
        log.line(format!("Started {}", spec.name));
    }
    // Anonymous volumes were handed to the new container by name; keep them.
    d.remove_container(
        &old_id,
        Some(RemoveContainerOptions {
            force: true,
            v: false,
            link: false,
        }),
    )
    .await
    .map_err(err)?;
    log.line("Removed the old container");
    state.docker_cache.invalidate_list().await;
    Ok(new_id)
}

/// Id of the container Nexus runs in, if it runs in one. Docker bind-mounts the container's
/// hostname and resolv.conf from `/var/lib/docker/containers/<id>/`, which shows in mountinfo.
pub(super) fn own_container_id() -> Option<String> {
    let info = std::fs::read_to_string("/proc/self/mountinfo").ok()?;
    info.split_whitespace().find_map(|field| {
        let rest = field.split("/containers/").nth(1)?;
        let id = rest.split('/').next()?;
        (id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit())).then(|| id.to_string())
    })
}

#[derive(Deserialize)]
pub struct RemoveQuery {
    force: Option<bool>,
    /// Also remove its anonymous volumes.
    volumes: Option<bool>,
}

pub async fn remove(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<RemoveQuery>,
) -> AppResult<Json<Value>> {
    let d = manage(&state)?;
    d.remove_container(
        &id,
        Some(RemoveContainerOptions {
            force: q.force.unwrap_or(false),
            v: q.volumes.unwrap_or(false),
            link: false,
        }),
    )
    .await?;
    state.docker_cache.invalidate_list().await;
    tracing::info!(container = %id, "container removed");
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct RenameInput {
    name: String,
}

pub async fn rename(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(input): Json<RenameInput>,
) -> AppResult<Json<Value>> {
    let d = manage(&state)?;
    let name = input.name.trim();
    if !valid_container_name(name) {
        return Err(AppError::bad_request("Use letters, digits, '.', '_' or '-'"));
    }
    d.rename_container(&id, RenameContainerOptions { name: name.into() })
        .await?;
    state.docker_cache.invalidate_list().await;
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_like_a_shell() {
        assert_eq!(split_command("").unwrap(), Vec::<String>::new());
        assert_eq!(split_command("a b  c").unwrap(), vec!["a", "b", "c"]);
        assert_eq!(
            split_command(r#"sh -c "echo 'hi there'""#).unwrap(),
            vec!["sh", "-c", "echo 'hi there'"]
        );
        assert_eq!(split_command(r"a\ b 'c d'").unwrap(), vec!["a b", "c d"]);
        assert_eq!(split_command("''").unwrap(), vec![""]);
        assert!(split_command("'open").is_err());
    }

    #[test]
    fn join_round_trips() {
        let args: Vec<String> = ["sh", "-c", "echo 'x' && ls", "", "--flag=1"].map(String::from).into();
        assert_eq!(split_command(&join_command(&args)).unwrap(), args);
    }

    fn sample() -> (Value, Value) {
        let inspect = json!({
            "Id": "0123456789abcdef0123",
            "Name": "/web",
            "Image": "sha256:old",
            "Config": {
                "Hostname": "0123456789ab",
                "Image": "nginx:1.27",
                "Env": ["PATH=/usr/bin", "NGINX_VERSION=1.27", "TZ=Europe/Berlin"],
                "Cmd": ["nginx", "-g", "daemon off;"],
                "Entrypoint": ["/docker-entrypoint.sh"],
                "Labels": { "maintainer": "NGINX", "app": "web" },
                "ExposedPorts": { "80/tcp": {} }
            },
            "HostConfig": {
                "PortBindings": { "80/tcp": [{ "HostIp": "", "HostPort": "8080" }] },
                "Binds": ["/srv/www:/usr/share/nginx/html:ro"],
                "RestartPolicy": { "Name": "unless-stopped", "MaximumRetryCount": 0 },
                "NetworkMode": "bridge",
                "Memory": 268435456,
                "NanoCpus": 1500000000,
                "Privileged": false,
                "CapAdd": ["NET_ADMIN"],
                "Devices": [{ "PathOnHost": "/dev/dri", "PathInContainer": "/dev/dri", "CgroupPermissions": "rwm" }]
            },
            "Mounts": [
                { "Type": "bind", "Source": "/srv/www", "Destination": "/usr/share/nginx/html", "RW": false },
                { "Type": "volume", "Name": "abc123", "Source": "/var/lib/docker/volumes/abc123/_data", "Destination": "/cache", "RW": true }
            ],
            "NetworkSettings": { "Networks": {
                "bridge": { "IPAddress": "172.17.0.2", "NetworkID": "n1", "Aliases": null },
                "media": { "IPAddress": "172.20.0.5", "NetworkID": "n2", "Aliases": ["web", "0123456789ab"], "IPAMConfig": { "IPv4Address": "172.20.0.5" } }
            } },
            "State": { "Running": true }
        });
        let image = json!({
            "Env": ["PATH=/usr/bin", "NGINX_VERSION=1.27"],
            "Cmd": ["nginx", "-g", "daemon off;"],
            "Entrypoint": ["/docker-entrypoint.sh"],
            "Labels": { "maintainer": "NGINX" },
            "ExposedPorts": { "80/tcp": {} }
        });
        (inspect, image)
    }

    #[test]
    fn spec_leaves_out_image_defaults() {
        let (inspect, image) = sample();
        let s = spec_from(&inspect, &image);
        assert_eq!(s.name, "web");
        assert_eq!(s.env, vec!["TZ=Europe/Berlin"]);
        assert_eq!(s.command, "");
        assert_eq!(s.labels.len(), 1);
        assert_eq!(
            s.ports,
            vec![PortSpec {
                host_ip: "".into(),
                host: "8080".into(),
                container: "80".into(),
                protocol: "tcp".into()
            }]
        );
        assert_eq!(s.mounts.len(), 2);
        assert!(s.mounts[0].read_only && s.mounts[1].source == "abc123");
        assert_eq!(s.restart, "unless-stopped");
        assert_eq!(s.network, "bridge");
        assert_eq!(s.extra_networks, vec!["media"]);
        assert_eq!(s.memory_mb, 256);
        assert!((s.cpus - 1.5).abs() < 1e-9);
        assert_eq!(s.hostname, "");
    }

    #[test]
    fn recreate_body_keeps_unmanaged_settings() {
        let (inspect, image) = sample();
        let mut s = spec_from(&inspect, &image);
        s.image = "nginx:1.28".into();
        s.env.push("NEW=1".into());
        s.check().unwrap();
        let (body, extras) = create_body(&s, Some(&inspect), &image).unwrap();
        let v = serde_json::to_value(&body).unwrap();
        assert_eq!(v["Image"], "nginx:1.28");
        // Image defaults are dropped so the new image's own apply.
        assert_eq!(v["Env"], json!(["TZ=Europe/Berlin", "NEW=1"]));
        assert!(v.get("Entrypoint").is_none_or(Value::is_null));
        assert!(v.get("Cmd").is_none_or(Value::is_null));
        // Settings the spec doesn't know about survive.
        assert_eq!(v["HostConfig"]["CapAdd"], json!(["NET_ADMIN"]));
        assert_eq!(v["HostConfig"]["Devices"][0]["PathOnHost"], "/dev/dri");
        assert_eq!(
            v["HostConfig"]["Binds"],
            json!(["/srv/www:/usr/share/nginx/html:ro", "abc123:/cache"])
        );
        assert_eq!(v["HostConfig"]["PortBindings"]["80/tcp"][0]["HostPort"], "8080");
        // The static address on the second network is kept, the old id alias isn't.
        assert_eq!(extras.len(), 1);
        assert_eq!(extras[0].1["IPAMConfig"]["IPv4Address"], "172.20.0.5");
        assert_eq!(extras[0].1["Aliases"], json!(["web"]));
    }

    #[test]
    fn checks_specs() {
        let mut s = Spec {
            image: "nginx".into(),
            ..Default::default()
        };
        assert!(s.check().is_ok());
        assert_eq!(s.restart, "no");
        s.ports = vec![PortSpec {
            host: "8080".into(),
            container: "99999".into(),
            ..Default::default()
        }];
        assert!(s.check().is_err());
        s.ports.clear();
        s.mounts = vec![MountSpec {
            source: "data".into(),
            target: "relative".into(),
            read_only: false,
        }];
        assert!(s.check().is_err());
        s.mounts = vec![MountSpec {
            source: "../x".into(),
            target: "/x".into(),
            read_only: false,
        }];
        assert!(s.check().is_err());
        s.mounts.clear();
        s.name = "bad name".into();
        assert!(s.check().is_err());
    }
}
