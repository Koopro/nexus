//! Nexus: one binary per machine. Every node serves the agent API; a node with the panel
//! enabled is also the hub that serves the web UI and reaches the other nodes.

mod auth;
mod config;
mod discovery;
mod docker;
mod error;
mod homeassistant;
mod nodes;
mod power;
mod security;
mod setup;
mod shell;
mod system;

use std::{path::PathBuf, sync::Arc};

use anyhow::Context;
use axum::{
    Json, Router,
    extract::{Path, Query, Request, State},
    http::{HeaderValue, header},
    middleware,
    response::{IntoResponse, Response},
    routing::{any, delete, get, post, put},
};
use clap::{Parser, Subcommand};
use serde_json::{Value, json};
use tower_http::{
    compression::CompressionLayer,
    services::{ServeDir, ServeFile},
    trace::TraceLayer,
};

use crate::{config::Config, system::SharedMetrics};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone)]
pub struct AppState {
    pub cfg: Arc<Config>,
    pub docker: Option<bollard::Docker>,
    pub metrics: SharedMetrics,
    pub docker_cache: Arc<docker::Cache>,
    pub sessions: Arc<auth::Sessions>,
    pub registry: Arc<nodes::Registry>,
    pub http: reqwest::Client,
    pub discovery: Arc<discovery::Discovery>,
    pub setup: Arc<setup::Setup>,
    pub login_guard: Arc<security::LoginGuard>,
    pub homeassistant: Arc<homeassistant::Store>,
    /// Content-Security-Policy for the panel, with hashes of index.html's inline scripts.
    pub panel_csp: Option<Arc<str>>,
}

#[derive(Parser)]
#[command(name = "nexus", version, about = "Server control panel and agent")]
struct Cli {
    /// Path to nexus.toml.
    #[arg(
        short,
        long,
        env = "NEXUS_CONFIG",
        default_value = "/etc/nexus/nexus.toml",
        global = true
    )]
    config: PathBuf,
    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Run the agent (and the panel, if enabled). The default.
    Serve,
    /// Print a random agent token.
    GenToken,
    /// Read a password from stdin and print its Argon2 hash for panel.password_hash.
    HashPassword,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    match cli.cmd.unwrap_or(Cmd::Serve) {
        Cmd::GenToken => {
            let mut b = [0u8; 32];
            rand::fill(&mut b);
            println!("{}", hex::encode(b));
            Ok(())
        }
        Cmd::HashPassword => hash_password(),
        Cmd::Serve => serve(cli.config).await,
    }
}

fn hash_password() -> anyhow::Result<()> {
    use argon2::{Argon2, PasswordHasher};
    eprint!("Password: ");
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    let pw = line.trim_end_matches(['\r', '\n']);
    anyhow::ensure!(pw.len() >= 8, "use at least 8 characters");
    let hash = Argon2::default()
        .hash_password(pw.as_bytes())
        .map_err(|e| anyhow::anyhow!("hashing failed: {e}"))?;
    println!("{hash}");
    Ok(())
}

async fn serve(config_path: PathBuf) -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "nexus=info,tower_http=warn".into()),
        )
        .init();

    let cfg = Config::load(&config_path)?;
    std::fs::create_dir_all(&cfg.data_dir).with_context(|| format!("creating data_dir {}", cfg.data_dir.display()))?;

    let docker = if cfg.features.docker {
        match bollard::Docker::connect_with_local_defaults() {
            Ok(d) => match d.ping().await {
                Ok(_) => Some(d),
                Err(e) => {
                    tracing::warn!("Docker not reachable, container features off: {e}");
                    None
                }
            },
            Err(e) => {
                tracing::warn!("Docker not available: {e}");
                None
            }
        }
    } else {
        None
    };

    let mut state = AppState {
        discovery: discovery::Discovery::start(cfg.discovery.clone(), &cfg.data_dir),
        registry: Arc::new(nodes::Registry::load(&cfg.data_dir)?),
        setup: Arc::new(setup::Setup::load(
            &cfg.data_dir,
            cfg.panel.enabled,
            cfg.panel.password_hash.clone(),
        )?),
        homeassistant: Arc::new(homeassistant::Store::load(&cfg.data_dir)?),
        cfg: Arc::new(cfg),
        docker,
        metrics: system::spawn_sampler(),
        docker_cache: Arc::default(),
        sessions: Arc::default(),
        login_guard: Arc::default(),
        panel_csp: None,
        http: reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(5))
            .timeout(std::time::Duration::from_secs(30))
            .build()?,
    };

    if state.cfg.panel.enabled
        && let Ok(html) = std::fs::read_to_string(state.cfg.panel.dir.join("index.html"))
    {
        state.panel_csp = Some(security::panel_csp(&html).into());
    }
    if !state.cfg.allow_from.is_empty() {
        tracing::info!(
            "accepting connections only from {:?} and loopback",
            state.cfg.allow_from
        );
    }

    let app = build_app(state.clone());
    let listener = tokio::net::TcpListener::bind(state.cfg.listen)
        .await
        .with_context(|| format!("binding {}", state.cfg.listen))?;
    tracing::info!(
        "Nexus {VERSION} \"{}\" on http://{} (panel {}, docker {})",
        state.cfg.display_name(),
        state.cfg.listen,
        if state.cfg.panel.enabled { "on" } else { "off" },
        if state.docker.is_some() { "connected" } else { "off" },
    );
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown())
    .await?;
    Ok(())
}

async fn shutdown() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let term = async {
        if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            s.recv().await;
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! { _ = ctrl_c => {}, _ = term => {} }
}

/// The agent API every node serves under `/api/v1`.
fn agent_api(state: AppState) -> Router {
    Router::new()
        .route("/api/v1/info", get(info))
        .route("/api/v1/system", get(system_snapshot))
        .route("/api/v1/system/history", get(system_history))
        .route("/api/v1/containers", get(docker::list))
        .route("/api/v1/containers/{id}", get(docker::inspect))
        .route("/api/v1/containers/{id}/stats", get(docker::stats))
        .route("/api/v1/containers/{id}/logs", get(docker::logs))
        .route("/api/v1/containers/{id}/exec", get(docker::exec))
        .route("/api/v1/containers/{id}/{action}", post(docker::action))
        .route("/api/v1/shell", get(shell::host_shell))
        .route("/api/v1/power/{action}", post(power::power))
        .route("/api/v1/network", get(discovery::get_map))
        .route("/api/v1/network/scan", post(discovery::start_scan))
        .route(
            "/api/v1/homeassistant",
            get(homeassistant::overview).post(homeassistant::add),
        )
        .route(
            "/api/v1/homeassistant/{id}",
            put(homeassistant::edit).delete(homeassistant::remove),
        )
        .route("/api/v1/homeassistant/{id}/restart", post(homeassistant::restart))
        .route("/api/v1/homeassistant/{id}/update", post(homeassistant::install_update))
        .route("/api/v1/homeassistant/{id}/logs", get(homeassistant::logs))
        .route(
            "/api/v1/homeassistant/{id}/backups",
            get(homeassistant::backups).post(homeassistant::create_backup),
        )
        .route("/api/v1/homeassistant/{id}/entities", get(homeassistant::entities))
        .route(
            "/api/v1/homeassistant/{id}/entities/{entity_id}/toggle",
            post(homeassistant::toggle),
        )
        .route_layer(middleware::from_fn_with_state(state.clone(), auth::require_auth))
        // JSON shrinks 5-10x; matters for a Pi on Wi-Fi and for the hub proxy.
        .layer(api_compression())
        .with_state(state)
}

pub fn build_app(state: AppState) -> Router {
    let api = agent_api(state.clone());
    let mut app = api.clone();

    if state.cfg.panel.enabled {
        let local = api.clone();
        let hub = Router::new()
            .route("/api/nodes", get(nodes::list).post(nodes::add))
            .route("/api/nodes/{id}", delete(nodes::remove))
            .route("/api/setup/guide", post(setup::set_guide))
            .route(
                "/api/nodes/{id}/{*rest}",
                any(
                    move |st: State<AppState>, Path((id, rest)): Path<(String, String)>, req: Request| {
                        let local = local.clone();
                        async move { nodes::proxy(st, local, id, rest, req).await }
                    },
                ),
            )
            .route_layer(middleware::from_fn_with_state(state.clone(), auth::require_auth))
            .route("/api/auth/login", post(auth::login))
            .route("/api/auth/logout", post(auth::logout))
            .route("/api/auth/me", get(auth::me))
            .route("/api/setup", get(setup::status))
            .route("/api/setup/password", post(setup::set_password))
            .with_state(state.clone());

        let dir = &state.cfg.panel.dir;
        if !dir.join("index.html").exists() {
            tracing::warn!("panel files not found in {}; only the API will work", dir.display());
        }
        // `nuxt generate` writes .br and .gz next to each file, so nothing is compressed at runtime.
        let index = ServeFile::new(dir.join("index.html"))
            .precompressed_br()
            .precompressed_gzip();
        let spa = ServeDir::new(dir)
            .precompressed_br()
            .precompressed_gzip()
            .fallback(index);
        let spa = Router::new()
            .fallback_service(spa)
            .layer(middleware::from_fn(cache_headers));
        app = app.merge(hub.layer(api_compression())).fallback_service(spa);
    }

    // Outermost first: drop disallowed addresses, then cross-site requests, then add headers.
    app.layer(middleware::from_fn_with_state(
        state.clone(),
        security::security_headers,
    ))
    .layer(middleware::from_fn_with_state(state.clone(), security::same_origin))
    .layer(middleware::from_fn_with_state(state, security::allow_list))
    .layer(TraceLayer::new_for_http())
}

/// Compression for JSON. The fastest level keeps nearly all of the size win at a fraction of
/// the CPU, which matters on a Raspberry Pi answering a poll every two seconds.
fn api_compression() -> CompressionLayer {
    CompressionLayer::new().quality(tower_http::CompressionLevel::Fastest)
}

/// Hashed build assets never change, so the browser keeps them for a year and only revalidates
/// the HTML. Repeat visits then load nothing but index.html.
async fn cache_headers(req: Request, next: middleware::Next) -> Response {
    let immutable = req.uri().path().starts_with("/_nuxt/");
    let mut res = next.run(req).await;
    let value = if immutable && res.status().is_success() {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    res.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static(value));
    res
}

async fn info(State(state): State<AppState>) -> Json<Value> {
    let snap = state.metrics.read().await.latest.clone();
    Json(json!({
        "name": state.cfg.display_name(),
        "version": VERSION,
        "hostname": snap.hostname,
        "os": snap.os,
        "arch": snap.arch,
        "features": state.cfg.features,
        "discovery": state.cfg.discovery.enabled,
        "docker": docker::engine_info(&state).await,
    }))
}

fn json_response(body: impl Into<axum::body::Body>) -> Response {
    ([(header::CONTENT_TYPE, "application/json")], body.into()).into_response()
}

async fn system_snapshot(State(state): State<AppState>) -> Response {
    let m = state.metrics.read().await;
    if m.latest_json.is_empty() {
        // Before the first sample.
        return Json(&m.latest).into_response();
    }
    json_response(m.latest_json.clone())
}

#[derive(serde::Deserialize)]
struct HistoryQuery {
    /// Only points newer than this unix time, so a live chart fetches what it lacks.
    since: Option<u64>,
}

async fn system_history(State(state): State<AppState>, Query(q): Query<HistoryQuery>) -> Response {
    json_response(state.metrics.read().await.history_json(q.since.unwrap_or(0)))
}
