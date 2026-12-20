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
    homepage_preview: tokio::sync::Mutex<()>,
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

const HOMEPAGE_SCAN_LIMIT: usize = 128;
const HOMEPAGE_RESULT_LIMIT: usize = 48;

#[derive(Debug, Serialize)]
struct HomepageApp {
    name: String,
    href: String,
    group: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct HomepagePreview {
    items: Vec<HomepageApp>,
    limited: bool,
}

fn homepage_text(value: &str) -> Option<String> {
    let clean = value.trim();
    (!clean.is_empty()
        && clean.len() <= 96
        && !value.chars().any(|c| {
            c.is_control()
                || matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        }))
    .then(|| clean.to_owned())
}

fn homepage_href(value: &str) -> Option<String> {
    if value.len() > 1024
        || value
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '\\' | '?' | '#' | '{' | '}'))
    {
        return None;
    }
    let authority = value
        .strip_prefix("https://")
        .or_else(|| value.strip_prefix("http://"))?
        .split('/')
        .next()?;
    if authority.is_empty() || authority.contains('@') || authority.contains('%') {
        return None;
    }
    let url = reqwest::Url::parse(value).ok()?;
    (matches!(url.scheme(), "http" | "https")
        && url.has_host()
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none()
        && url.as_str().len() <= 1024)
        .then(|| url.into())
}

fn homepage_app(labels: &HashMap<String, String>) -> Option<HomepageApp> {
    Some(HomepageApp {
        name: homepage_text(labels.get("homepage.name")?)?,
        href: homepage_href(labels.get("homepage.href")?)?,
        group: labels.get("homepage.group").and_then(|v| homepage_text(v)),
    })
}

fn project_homepage(rows: Vec<bollard::models::ContainerSummary>) -> HomepagePreview {
    let mut limited = rows.len() >= HOMEPAGE_SCAN_LIMIT;
    let mut items: Vec<_> = rows
        .into_iter()
        .take(HOMEPAGE_SCAN_LIMIT)
        .filter_map(|row| row.labels.as_ref().and_then(homepage_app))
        .collect();
    items.sort_unstable_by(|a, b| (&a.href, &a.name, &a.group).cmp(&(&b.href, &b.name, &b.group)));
    items.dedup_by(|a, b| a.href == b.href);
    items.sort_unstable_by(|a, b| (&a.group, &a.name, &a.href).cmp(&(&b.group, &b.name, &b.href)));
    if items.len() > HOMEPAGE_RESULT_LIMIT {
        items.truncate(HOMEPAGE_RESULT_LIMIT);
        limited = true;
    }
    HomepagePreview { items, limited }
}

/// One explicit Docker metadata read. Never inspect a container or visit a link in its labels.
pub async fn homepage_preview(State(state): State<AppState>) -> AppResult<Json<HomepagePreview>> {
    let d = docker(&state)?;
    let _active = state
        .docker_cache
        .homepage_preview
        .try_lock()
        .map_err(|_| AppError::unavailable("A Homepage preview is already loading on this node"))?;
    Ok(Json(read_homepage_preview(d).await?))
}

async fn read_homepage_preview(d: &Docker) -> AppResult<HomepagePreview> {
    let opts = ListContainersOptions {
        all: true,
        limit: Some(HOMEPAGE_SCAN_LIMIT as i32),
        filters: Some(HashMap::from([(
            "label".into(),
            vec!["homepage.name".into(), "homepage.href".into()],
        )])),
        ..Default::default()
    };
    let rows = tokio::time::timeout(Duration::from_secs(5), d.list_containers(Some(opts)))
        .await
        .map_err(|_| AppError::unavailable("Docker did not answer the Homepage preview"))?
        .map_err(|_| AppError::unavailable("Docker Homepage labels could not be read"))?;
    Ok(project_homepage(rows))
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
    Ok(stream_logs(
        d,
        id,
        q.tail.unwrap_or(300).min(5000),
        q.timestamps.unwrap_or(false),
        ws,
        None,
    ))
}

/// Single read-only Docker log transport, also used for exact-scope stack log selections.
/// The stack view keeps a conservative frame/rate budget without altering the existing
/// single-container terminal transport's limits or error protocol.
pub(crate) fn stream_logs(
    d: Docker,
    id: String,
    tail: u32,
    timestamps: bool,
    ws: WebSocketUpgrade,
    stack_slot: Option<tokio::sync::SemaphorePermit<'static>>,
) -> Response {
    ws.on_upgrade(move |socket| async move {
        // Keep the node-wide slot until transport cleanup, including client disconnect.
        let bounded = stack_slot.is_some();
        let _stack_slot = stack_slot;
        let deadline = tokio::time::sleep(crate::nodes::STACK_LOG_TTL);
        tokio::pin!(deadline);
        const STACK_FRAME_LIMIT: usize = 8192;
        const STACK_SECOND_LIMIT: usize = 256 * 1024;
        const STACK_FRAME_COUNT_LIMIT: usize = 600;
        let opts = LogsOptions {
            follow: true,
            stdout: true,
            stderr: true,
            timestamps,
            tail: tail.to_string(),
            ..Default::default()
        };
        let mut budget_start = Instant::now();
        let mut bytes_remaining = STACK_SECOND_LIMIT;
        let mut frames_remaining = STACK_FRAME_COUNT_LIMIT;
        let mut logs = d.logs(&id, Some(opts));
        let (mut tx, mut rx) = socket.split();
        loop {
            tokio::select! {
                _ = &mut deadline, if bounded => {
                    let _ = crate::nodes::relay_send(&mut tx, Message::Text("nexus_log_expired".into()), true).await;
                    break;
                }
                item = logs.next() => match item {
                    Some(Ok(chunk)) => {
                        let bytes = chunk.into_bytes();
                        if bounded {
                            if budget_start.elapsed() >= Duration::from_secs(1) {
                                budget_start = Instant::now();
                                bytes_remaining = STACK_SECOND_LIMIT;
                                frames_remaining = STACK_FRAME_COUNT_LIMIT;
                            }
                            if bytes.len() > bytes_remaining || frames_remaining == 0 {
                                let _ = crate::nodes::relay_send(&mut tx, Message::Text("nexus_log_budget".into()), true).await;
                                break;
                            }
                            bytes_remaining -= bytes.len();
                            frames_remaining -= 1;
                            // Bollard has already decoded the Docker log frame here. This
                            // limits what Nexus forwards, not the daemon or decoder's memory.
                            if bytes.len() > STACK_FRAME_LIMIT {
                                if !crate::nodes::relay_send(&mut tx, Message::Text("nexus_log_dropped".into()), true).await { break; }
                                continue;
                            }
                        }
                        if !crate::nodes::relay_send(&mut tx, Message::Binary(bytes), bounded).await { break; }
                    }
                    Some(Err(e)) => {
                        let text = if bounded { "nexus_log_error".into() } else { format!("\r\n[nexus] log stream error: {e}\r\n") };
                        let _ = crate::nodes::relay_send(&mut tx, Message::Text(text.into()), bounded).await;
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
    })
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

#[cfg(test)]
mod homepage_tests {
    use super::*;

    #[test]
    fn homepage_exports_only_safe_label_fields() {
        let labels = HashMap::from([
            ("homepage.name".into(), "  Media library  ".into()),
            ("homepage.href".into(), "https://MEDIA.lan/web/".into()),
            ("homepage.group".into(), "Media".into()),
            ("homepage.widget.key".into(), "fixture-ignore-this".into()),
            ("homepage.icon".into(), "fixture-ignore-that".into()),
        ]);
        let row = homepage_app(&labels).unwrap();
        assert_eq!(
            json!(row),
            json!({"name":"Media library", "href":"https://media.lan/web/", "group":"Media"})
        );
        assert!(homepage_text("unexpected\nline").is_none());
        assert!(homepage_text("direction\u{202e}change").is_none());
    }

    #[test]
    fn homepage_urls_are_plain_web_links_without_credentials() {
        assert_eq!(
            homepage_href("http://[fd00::1]:8096/").as_deref(),
            Some("http://[fd00::1]:8096/")
        );
        assert_eq!(
            homepage_href("https://media.lan").as_deref(),
            Some("https://media.lan/")
        );
        for invalid in [
            "javascript:example",
            "//media.lan",
            "http:media.lan",
            "https:///media.lan",
            "https://@media.lan",
            "https://demo:fixture@media.lan",
            "https://media.lan/?key=fixture",
            "https://media.lan/#example",
            "https://media.lan/{{VARIABLE}}",
            "https://media.lan/contains whitespace",
            "http://media.lan\n",
            "ftp://media.lan/",
        ] {
            assert!(homepage_href(invalid).is_none());
        }
    }

    #[tokio::test]
    async fn homepage_reads_only_container_list_without_visiting_the_links() {
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };
        let sink = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let label_href = format!("http://{}/media", sink.local_addr().unwrap());
        let engine = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = format!("http://{}", engine.local_addr().unwrap());
        let calls = Arc::new(AtomicUsize::new(0));
        let witness = calls.clone();
        let input_href = label_href.clone();
        let stub = axum::Router::new().fallback(move |uri: axum::http::Uri| {
            let calls = witness.clone();
            let input_href = input_href.clone();
            async move {
                assert!(uri.path().ends_with("/containers/json"));
                let request = reqwest::Url::parse(&format!("http://fixture{uri}")).unwrap();
                let query: HashMap<_, _> = request.query_pairs().collect();
                assert_eq!(query["limit"], "128");
                assert_eq!(serde_json::from_str::<Value>(&query["filters"]).unwrap(), json!({"label":["homepage.name","homepage.href"]}));
                calls.fetch_add(1, Ordering::SeqCst);
                Json(json!([{"Labels":{"homepage.name":"Fixture", "homepage.href":input_href, "homepage.widget.key":"ignored"}}]))
            }
        });
        let server = tokio::spawn(async move { axum::serve(engine, stub).await.unwrap() });
        let docker = Docker::connect_with_http(&addr, 2, bollard::API_DEFAULT_VERSION).unwrap();
        let preview = read_homepage_preview(&docker).await.unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(
            json!(preview),
            json!({"items":[{"name":"Fixture","href":label_href,"group":null}], "limited":false})
        );
        assert!(
            tokio::time::timeout(Duration::from_millis(100), sink.accept())
                .await
                .is_err()
        );
        server.abort();
    }

    #[test]
    fn homepage_results_are_deduplicated_and_bounded() {
        let rows = (0..160)
            .map(|i| bollard::models::ContainerSummary {
                labels: Some(HashMap::from([
                    ("homepage.name".into(), format!("App {i}")),
                    ("homepage.href".into(), format!("https://host{}.lan/", i / 2)),
                ])),
                ..Default::default()
            })
            .collect();
        let result = project_homepage(rows);
        assert_eq!(result.items.len(), HOMEPAGE_RESULT_LIMIT);
        assert!(result.limited);
        assert!(result.items.iter().all(|row| row.group.is_none()));
        let distinct: std::collections::BTreeSet<_> = result.items.iter().map(|x| &x.href).collect();
        assert_eq!(distinct.len(), result.items.len());
    }
}
