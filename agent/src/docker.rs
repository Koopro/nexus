//! Docker: list, inspect, control, logs and interactive exec consoles.

use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};

use axum::{
    Json,
    extract::{
        Path, Query, State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::header,
    response::{IntoResponse, Response},
};
use bollard::{
    Docker,
    exec::{ResizeExecOptions, StartExecOptions, StartExecResults},
    models::ExecConfig,
    query_parameters::{
        KillContainerOptions, ListContainersOptions, LogsOptions, RestartContainerOptions, StartContainerOptions,
        StatsOptions, StopContainerOptions,
    },
};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;

use crate::{
    AppState,
    error::{AppError, AppResult},
};

fn docker(state: &AppState) -> AppResult<&Docker> {
    if !state.cfg.features.docker {
        return Err(AppError::forbidden("Docker control is disabled on this node"));
    }
    state
        .docker
        .as_ref()
        .ok_or_else(|| AppError::unavailable("Docker is not reachable on this node"))
}

/// How long a container list stays fresh. The fleet poller, the containers page and the
/// command palette all ask for it; within this window they share one Docker call.
const LIST_TTL: Duration = Duration::from_millis(1500);
const ENGINE_TTL: Duration = Duration::from_secs(60);

/// Short-lived caches in front of the Docker API, which is slow compared to everything else.
#[derive(Default)]
pub struct Cache {
    /// Serialized container list. The async mutex also makes concurrent callers wait for one
    /// Docker call instead of each starting their own.
    list: tokio::sync::Mutex<Option<(Instant, bytes::Bytes)>>,
    engine: tokio::sync::Mutex<Option<(Instant, Option<Value>)>>,
    /// Last CPU counters per container, so stats can use Docker's fast one-shot mode and
    /// compute usage from the previous call instead of waiting a second for Docker to sample.
    cpu: Mutex<HashMap<String, CpuSample>>,
}

#[derive(Clone, Copy)]
struct CpuSample {
    total: f64,
    system: f64,
    at: Instant,
}

impl Cache {
    pub async fn invalidate_list(&self) {
        *self.list.lock().await = None;
    }
}

fn json_bytes(b: bytes::Bytes) -> Response {
    ([(header::CONTENT_TYPE, "application/json")], b).into_response()
}

#[derive(Serialize)]
pub struct ContainerRow {
    id: String,
    name: String,
    image: String,
    state: String,
    status: String,
    created: i64,
    ports: Vec<String>,
    compose_project: Option<String>,
    compose_service: Option<String>,
}

pub async fn list(State(state): State<AppState>) -> AppResult<Response> {
    let d = docker(&state)?;
    let mut cached = state.docker_cache.list.lock().await;
    if let Some((at, body)) = cached.as_ref()
        && at.elapsed() < LIST_TTL
    {
        return Ok(json_bytes(body.clone()));
    }
    let rows = list_rows(d).await?;
    let body = bytes::Bytes::from(serde_json::to_vec(&rows).map_err(anyhow::Error::from)?);
    *cached = Some((Instant::now(), body.clone()));
    Ok(json_bytes(body))
}

pub async fn list_rows(d: &Docker) -> AppResult<Vec<ContainerRow>> {
    let opts = ListContainersOptions {
        all: true,
        ..Default::default()
    };
    let mut rows: Vec<ContainerRow> = d
        .list_containers(Some(opts))
        .await?
        .into_iter()
        .map(|c| {
            let labels = c.labels.unwrap_or_default();
            let mut ports: Vec<String> = c
                .ports
                .unwrap_or_default()
                .into_iter()
                .filter_map(|p| {
                    let public = p.public_port?;
                    let proto = p.typ.map(|t| t.to_string()).unwrap_or_else(|| "tcp".into());
                    Some(format!("{public}→{}/{proto}", p.private_port))
                })
                .collect();
            ports.sort();
            ports.dedup();
            ContainerRow {
                id: c.id.unwrap_or_default(),
                name: c
                    .names
                    .and_then(|n| n.into_iter().next())
                    .map(|n| n.trim_start_matches('/').to_string())
                    .unwrap_or_default(),
                image: c.image.unwrap_or_default(),
                state: c.state.map(|s| s.to_string()).unwrap_or_default(),
                status: c.status.unwrap_or_default(),
                created: c.created.unwrap_or(0),
                ports,
                compose_project: labels.get("com.docker.compose.project").cloned(),
                compose_service: labels.get("com.docker.compose.service").cloned(),
            }
        })
        .collect();
    rows.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(rows)
}

pub async fn inspect(State(state): State<AppState>, Path(id): Path<String>) -> AppResult<Json<Value>> {
    let d = docker(&state)?;
    let info = d.inspect_container(&id, None).await?;
    Ok(Json(serde_json::to_value(info).map_err(anyhow::Error::from)?))
}

pub async fn action(
    State(state): State<AppState>,
    Path((id, action)): Path<(String, String)>,
) -> AppResult<Json<Value>> {
    let d = docker(&state)?;
    match action.as_str() {
        "start" => {
            d.start_container(&id, None::<StartContainerOptions>).await?;
        }
        "stop" => {
            d.stop_container(
                &id,
                Some(StopContainerOptions {
                    t: Some(10),
                    signal: None,
                }),
            )
            .await?;
        }
        "restart" => {
            d.restart_container(
                &id,
                Some(RestartContainerOptions {
                    t: Some(10),
                    signal: None,
                }),
            )
            .await?
        }
        "kill" => d.kill_container(&id, None::<KillContainerOptions>).await?,
        "pause" => d.pause_container(&id).await?,
        "unpause" => d.unpause_container(&id).await?,
        other => return Err(AppError::bad_request(format!("unknown action '{other}'"))),
    }
    state.docker_cache.invalidate_list().await;
    tracing::info!(container = %id, %action, "container action");
    Ok(Json(json!({ "ok": true })))
}

async fn one_shot_stats(d: &Docker, id: &str) -> AppResult<Value> {
    // `one_shot` skips the second sample Docker otherwise waits about a second for.
    let mut stream = d.stats(
        id,
        Some(StatsOptions {
            stream: false,
            one_shot: true,
        }),
    );
    let s = stream.next().await.ok_or_else(|| AppError::not_found("no stats"))??;
    Ok(serde_json::to_value(s).map_err(anyhow::Error::from)?)
}

fn cpu_sample(v: &Value) -> CpuSample {
    let num = |p: &str| v.pointer(p).and_then(Value::as_f64).unwrap_or(0.0);
    CpuSample {
        total: num("/cpu_stats/cpu_usage/total_usage"),
        system: num("/cpu_stats/system_cpu_usage"),
        at: Instant::now(),
    }
}

/// CPU and memory usage for a running container.
pub async fn stats(State(state): State<AppState>, Path(id): Path<String>) -> AppResult<Json<Value>> {
    let d = docker(&state)?;
    let v = one_shot_stats(d, &id).await?;
    let now = cpu_sample(&v);
    let prev = {
        let mut m = state.docker_cache.cpu.lock().unwrap();
        // Forget containers nobody has looked at for a while.
        m.retain(|_, s| s.at.elapsed() < Duration::from_secs(120));
        m.insert(id.clone(), now)
    };
    let prev = match prev {
        Some(p) if now.system > p.system => p,
        // First look at this container: take a short second sample instead of Docker's 1 s one.
        _ => {
            tokio::time::sleep(Duration::from_millis(250)).await;
            let v2 = one_shot_stats(d, &id).await?;
            let later = cpu_sample(&v2);
            state.docker_cache.cpu.lock().unwrap().insert(id.clone(), later);
            return stats_body(&v2, Some((now, later)));
        }
    };
    stats_body(&v, Some((prev, now)))
}

fn stats_body(v: &Value, cpu_window: Option<(CpuSample, CpuSample)>) -> AppResult<Json<Value>> {
    let num = |p: &str| v.pointer(p).and_then(Value::as_f64).unwrap_or(0.0);
    let cpus = v
        .pointer("/cpu_stats/online_cpus")
        .and_then(Value::as_f64)
        .unwrap_or(1.0);
    let cpu = match cpu_window {
        Some((a, b)) if b.system > a.system && b.total >= a.total => {
            (b.total - a.total) / (b.system - a.system) * cpus * 100.0
        }
        _ => 0.0,
    };

    // Match `docker stats`: page cache does not count as used memory.
    let cache = v
        .pointer("/memory_stats/stats/inactive_file")
        .or_else(|| v.pointer("/memory_stats/stats/total_inactive_file"))
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let mem_used = (num("/memory_stats/usage") - cache).max(0.0);

    let (mut rx, mut tx) = (0.0, 0.0);
    if let Some(nets) = v.get("networks").and_then(Value::as_object) {
        for n in nets.values() {
            rx += n.get("rx_bytes").and_then(Value::as_f64).unwrap_or(0.0);
            tx += n.get("tx_bytes").and_then(Value::as_f64).unwrap_or(0.0);
        }
    }

    Ok(Json(json!({
        "cpu_percent": cpu,
        "memory_used": mem_used as u64,
        "memory_limit": num("/memory_stats/limit") as u64,
        "net_rx": rx as u64,
        "net_tx": tx as u64,
        "pids": num("/pids_stats/current") as u64,
    })))
}

#[derive(Deserialize)]
pub struct LogsQuery {
    tail: Option<u32>,
    timestamps: Option<bool>,
}

/// Streams logs over a WebSocket, starting with the last `tail` lines and then following.
pub async fn logs(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<LogsQuery>,
    ws: WebSocketUpgrade,
) -> AppResult<Response> {
    let d = docker(&state)?.clone();
    Ok(ws.on_upgrade(move |socket| async move {
        let opts = LogsOptions {
            follow: true,
            stdout: true,
            stderr: true,
            timestamps: q.timestamps.unwrap_or(false),
            tail: q.tail.unwrap_or(300).min(5000).to_string(),
            ..Default::default()
        };
        let mut logs = d.logs(&id, Some(opts));
        let (mut tx, mut rx) = socket.split();
        loop {
            tokio::select! {
                item = logs.next() => match item {
                    Some(Ok(chunk)) => {
                        if tx.send(Message::Binary(chunk.into_bytes())).await.is_err() { break; }
                    }
                    Some(Err(e)) => {
                        let _ = tx.send(Message::Text(format!("\r\n[nexus] log stream error: {e}\r\n").into())).await;
                        break;
                    }
                    None => break,
                },
                msg = rx.next() => match msg {
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                    _ => {}
                },
            }
        }
    }))
}

#[derive(Deserialize)]
pub struct ExecQuery {
    /// Command to run. Defaults to bash if present, else sh.
    cmd: Option<String>,
    user: Option<String>,
    cols: Option<u16>,
    rows: Option<u16>,
}

/// Control messages the terminal sends as text frames. Keystrokes arrive as binary frames.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum TermControl {
    Resize { cols: u16, rows: u16 },
}

pub async fn exec(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<ExecQuery>,
    ws: WebSocketUpgrade,
) -> AppResult<Response> {
    if !state.cfg.features.container_exec {
        return Err(AppError::forbidden("Container consoles are disabled on this node"));
    }
    let d = docker(&state)?.clone();
    let cmd = match q.cmd.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
        Some(c) => vec!["/bin/sh".to_string(), "-c".into(), format!("exec {c}")],
        None => vec![
            "/bin/sh".to_string(),
            "-c".into(),
            "if command -v bash >/dev/null 2>&1; then exec bash; else exec sh; fi".into(),
        ],
    };
    let (cols, rows) = (q.cols.unwrap_or(120), q.rows.unwrap_or(32));
    let created = d
        .create_exec(
            &id,
            ExecConfig {
                attach_stdin: Some(true),
                attach_stdout: Some(true),
                attach_stderr: Some(true),
                tty: Some(true),
                console_size: Some(vec![rows as usize, cols as usize]),
                env: Some(vec!["TERM=xterm-256color".into()]),
                cmd: Some(cmd),
                user: q.user.filter(|u| !u.is_empty()),
                ..Default::default()
            },
        )
        .await?;
    tracing::info!(container = %id, exec = %created.id, "console opened");

    Ok(ws.on_upgrade(move |socket| async move {
        if let Err(e) = run_exec(d, created.id, socket, cols, rows).await {
            tracing::warn!("console ended with error: {e:#}");
        }
    }))
}

async fn run_exec(d: Docker, exec_id: String, socket: WebSocket, cols: u16, rows: u16) -> anyhow::Result<()> {
    let started = d
        .start_exec(
            &exec_id,
            Some(StartExecOptions {
                detach: false,
                tty: true,
                output_capacity: None,
            }),
        )
        .await?;
    let StartExecResults::Attached { mut output, mut input } = started else {
        anyhow::bail!("exec started detached");
    };
    let _ = d
        .resize_exec(
            &exec_id,
            ResizeExecOptions {
                height: rows,
                width: cols,
            },
        )
        .await;

    let (mut tx, mut rx) = socket.split();
    loop {
        tokio::select! {
            out = output.next() => match out {
                Some(Ok(chunk)) => tx.send(Message::Binary(chunk.into_bytes())).await?,
                Some(Err(e)) => return Err(e.into()),
                None => {
                    let _ = tx.send(Message::Text("\r\n[nexus] process exited\r\n".into())).await;
                    let _ = tx.send(Message::Close(None)).await;
                    return Ok(());
                }
            },
            msg = rx.next() => match msg {
                Some(Ok(Message::Binary(b))) => { input.write_all(&b).await?; input.flush().await?; }
                Some(Ok(Message::Text(t))) => {
                    if let Ok(TermControl::Resize { cols, rows }) = serde_json::from_str(t.as_str()) {
                        let _ = d.resize_exec(&exec_id, ResizeExecOptions { height: rows, width: cols }).await;
                    }
                }
                Some(Ok(Message::Close(_))) | None => {
                    // Ending the session: send EOF / Ctrl-D so the shell exits.
                    let _ = input.write_all(&[4]).await;
                    let _ = input.shutdown().await;
                    return Ok(());
                }
                Some(Ok(_)) => {}
                Some(Err(e)) => return Err(e.into()),
            },
        }
    }
}

/// Basic Docker engine facts for the node page, cached for a minute.
pub async fn engine_info(state: &AppState) -> Option<Value> {
    let d = state.docker.as_ref()?;
    let mut cached = state.docker_cache.engine.lock().await;
    if let Some((at, v)) = cached.as_ref()
        && at.elapsed() < ENGINE_TTL
    {
        return v.clone();
    }
    let v = fetch_engine_info(d).await;
    *cached = Some((Instant::now(), v.clone()));
    v
}

async fn fetch_engine_info(d: &Docker) -> Option<Value> {
    let v = d.version().await.ok()?;
    let mut m: HashMap<&str, Value> = HashMap::new();
    m.insert("version", json!(v.version));
    m.insert("api_version", json!(v.api_version));
    Some(json!(m))
}
