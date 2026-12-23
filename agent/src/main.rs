//! Nexus: one binary per machine. Every node serves the agent API; a node with the panel
//! enabled is also the hub that serves the web UI and reaches the other nodes.

#[macro_use]
mod lang;

mod accounts;
mod alerts;
mod apikeys;
mod audit;
mod auth;
mod backup;
mod config;
mod cron;
mod dashboard;
mod database_browser;
mod discovery;
mod docker;
mod error;
mod health;
mod history;
mod manage;
mod monitor;
mod nodes;
mod plugins;
mod power;
mod push;
mod remote;
mod report;
mod roles;
mod security;
mod selfupdate;
mod service_passport;
mod services;
mod setup;
mod shell;
mod system;
mod ups;
mod users;
mod wake;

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

#[cfg(target_env = "musl")]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone)]
pub struct AppState {
    pub cfg: Arc<Config>,
    pub docker: Option<bollard::Docker>,
    pub metrics: SharedMetrics,
    pub docker_cache: Arc<docker::Cache>,
    pub health: Arc<health::Health>,
    pub manage: Arc<manage::Manager>,
    pub sessions: Arc<auth::Sessions>,
    pub registry: Arc<nodes::Registry>,
    pub http: reqwest::Client,
    pub discovery: Arc<discovery::Discovery>,
    pub setup: Arc<setup::Setup>,
    pub users: Arc<users::Users>,
    pub api_keys: Arc<apikeys::ApiKeys>,
    pub audit: Arc<audit::Audit>,
    pub dashboard: Arc<dashboard::Dashboard>,
    pub service_passports: Arc<service_passport::Passports>,
    pub login_guard: Arc<security::LoginGuard>,
    pub plugins: Arc<plugins::Plugins>,
    pub monitoring: Arc<monitor::Monitoring>,
    pub cron: Arc<cron::Checks>,
    pub wake: Arc<wake::Wake>,
    pub alerts: Arc<alerts::Alerts>,
    pub backups: Arc<backup::Backups>,
    pub report: Arc<report::Report>,
    pub push: Arc<push::Push>,
    pub ups: Arc<ups::Ups>,
    pub selfupdate: Arc<selfupdate::SelfUpdate>,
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
    /// Locked out? Sets a new password for a panel account (read from stdin) and turns off its
    /// two-factor sign-in. Creates it as an admin if there is no such account. Restart after.
    ResetPassword {
        #[arg(default_value = "admin")]
        username: String,
    },
    /// Check that nexus.toml loads, then exit. Run by an update on the new binary before it is
    /// put in place.
    CheckConfig,
    /// Write a first nexus.toml with safe defaults, unless one exists.
    Init {
        /// hub serves the web panel; agent is a machine the hub controls.
        #[arg(value_enum)]
        role: config::Role,
        /// Token the hub uses to reach this machine (hex). A new one is made if not given.
        #[arg(long, env = "NEXUS_AGENT_TOKEN", hide_env_values = true)]
        token: Option<String>,
        #[arg(long, default_value = "/var/lib/nexus")]
        data_dir: PathBuf,
        /// Replace an existing config.
        #[arg(long)]
        force: bool,
    },
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    match cli.cmd.unwrap_or(Cmd::Serve) {
        Cmd::GenToken => {
            println!("{}", new_token());
            Ok(())
        }
        Cmd::HashPassword => hash_password(),
        Cmd::CheckConfig => {
            Config::load(&cli.config)?;
            Ok(())
        }
        Cmd::ResetPassword { username } => reset_password(&cli.config, username).await,
        Cmd::Init {
            role,
            token,
            data_dir,
            force,
        } => init(&cli.config, role, token, &data_dir, force),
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

async fn reset_password(config: &std::path::Path, username: String) -> anyhow::Result<()> {
    let cfg = Config::load(config)?;
    anyhow::ensure!(users::valid_username(&username), "not a valid user name");
    eprint!("New password for {username}: ");
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    let pw = line.trim_end_matches(['\r', '\n']).to_owned();
    users::check_password_rules(&pw).map_err(anyhow::Error::msg)?;
    let hash = users::hash_password(pw).await?;
    let store = users::Users::load(
        &cfg.data_dir,
        setup::legacy_password_hash(&cfg.data_dir, cfg.panel.password_hash.clone()),
    )?;
    let created = store
        .update(move |all| {
            if let Some(u) = all.iter_mut().find(|u| u.username.eq_ignore_ascii_case(&username)) {
                u.password_hash = hash;
                u.totp = None;
                u.recovery.clear();
                u.disabled = false;
                return Ok(false);
            }
            all.push(users::User {
                id: users::new_id(),
                username,
                role: users::Role::Admin,
                password_hash: hash,
                totp: None,
                recovery: vec![],
                disabled: false,
                created: users::now(),
                last_login: None,
            });
            Ok(true)
        })
        .await
        .map_err(|e| anyhow::anyhow!(e.1))?;
    eprintln!(
        "{} Restart Nexus to use it: sudo systemctl restart nexus",
        if created {
            "Admin account created."
        } else {
            "Password set, two-factor sign-in off."
        }
    );
    Ok(())
}

fn new_token() -> String {
    let mut b = [0u8; 32];
    rand::fill(&mut b);
    hex::encode(b)
}

fn init(
    path: &std::path::Path,
    role: config::Role,
    token: Option<String>,
    data_dir: &std::path::Path,
    force: bool,
) -> anyhow::Result<()> {
    if path.exists() && !force {
        eprintln!("Keeping existing {}", path.display());
        return Ok(());
    }
    let token = token.filter(|t| !t.is_empty()).unwrap_or_else(new_token);
    let toml = config::initial(role, &token, data_dir)?;
    setup::write_private(path, toml.as_bytes())?;
    eprintln!("Wrote {}", path.display());
    Ok(())
}

async fn serve(config_path: PathBuf) -> anyhow::Result<()> {
    use tracing_subscriber::{filter::Targets, prelude::*};
    // `Targets` instead of `EnvFilter`: the same `target=level` list without a regex engine.
    let filter = std::env::var("RUST_LOG").ok().and_then(|v| v.parse::<Targets>().ok());
    tracing_subscriber::registry()
        .with(tracing_subscriber::fmt::layer())
        .with(filter.unwrap_or_else(|| "nexus=info,tower_http=warn".parse().expect("valid filter")))
        .init();

    let cfg = Config::load(&config_path)?;
    std::fs::create_dir_all(&cfg.data_dir).with_context(|| format!("creating data_dir {}", cfg.data_dir.display()))?;
    // Right after an update: counts starts and goes back to the old version if this one fails.
    let update_pending = selfupdate::install::on_start(&cfg.data_dir)?;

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

    let users = Arc::new(users::Users::load(
        &cfg.data_dir,
        setup::legacy_password_hash(&cfg.data_dir, cfg.panel.password_hash.clone()),
    )?);
    let mut state = AppState {
        discovery: discovery::Discovery::start(cfg.discovery.clone(), &cfg.data_dir),
        registry: Arc::new(nodes::Registry::load(&cfg.data_dir)?),
        monitoring: Arc::new(monitor::Monitoring::load(&cfg.data_dir)?),
        cron: Arc::new(cron::Checks::load(&cfg.data_dir, cfg.panel.enabled)),
        wake: wake::Wake::load(&cfg.data_dir)?,
        alerts: Arc::new(alerts::Alerts::load(&cfg.data_dir)?),
        report: Arc::new(report::Report::load(&cfg.data_dir)?),
        push: Arc::new(push::Push::load(&cfg.data_dir)?),
        ups: Arc::new(ups::Ups::load(&cfg.data_dir)?),
        backups: Arc::new(backup::Backups::load(&cfg.data_dir, &config_path)?),
        selfupdate: selfupdate::SelfUpdate::load(&cfg, &config_path),
        setup: Arc::new(setup::Setup::load(
            &cfg.data_dir,
            cfg.panel.enabled,
            !users.is_empty(),
            cfg.panel.password_hash.is_some(),
        )?),
        users,
        api_keys: Arc::new(apikeys::ApiKeys::load(&cfg.data_dir)?),
        audit: Arc::new(audit::Audit::start(&cfg.data_dir)),
        plugins: plugins::Plugins::load(&cfg.data_dir)?,
        manage: manage::Manager::load(&cfg.data_dir)?,
        dashboard: dashboard::Dashboard::load(&cfg.data_dir)?,
        service_passports: Arc::new(service_passport::Passports::load(&cfg.data_dir)),
        sessions: Arc::new(auth::Sessions::take_over(&cfg.data_dir)),
        metrics: system::spawn_sampler(cfg.data_dir.clone()),
        cfg: Arc::new(cfg),
        docker,
        docker_cache: Arc::default(),
        health: Arc::default(),
        login_guard: Arc::default(),
        panel_csp: None,
        http: http_client(|| {
            reqwest::Client::builder()
                .connect_timeout(std::time::Duration::from_secs(5))
                .timeout(std::time::Duration::from_secs(30))
        })?,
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

    // Uptime checks run on the hub, which also sends the alerts.
    if state.cfg.panel.enabled {
        state.monitoring.start(&state).await;
        wake::Wake::start(state.clone());
        state.alerts.start(&state).await;
        backup::Backups::start(&state);
        manage::update_alerts::start(&state);
        report::start(&state);
        ups::start(&state);
        selfupdate::SelfUpdate::start(&state);
        discovery::local_name::start(&state);
    }
    remote::prepare(&state);
    // Every machine runs its own update schedule, so updates happen while the hub is off too.
    manage::autoupdate::start(&state);

    let app = build_app(state.clone());
    let listener = tokio::net::TcpListener::bind(state.cfg.listen)
        .await
        .with_context(|| format!("binding {}", state.cfg.listen))?;
    if update_pending {
        let data_dir = state.cfg.data_dir.clone();
        tokio::spawn(async move {
            tokio::time::sleep(selfupdate::install::CONFIRM_AFTER).await;
            selfupdate::install::confirm(&data_dir);
        });
    }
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

/// Builds an HTTP client that also works on a minimal system without CA certificates (no
/// ca-certificates package): Nexus must still start there. Plain http then works and https
/// fails per request. `make` is called again for the fallback, since a builder can't be cloned.
pub fn http_client(make: impl Fn() -> reqwest::ClientBuilder) -> reqwest::Result<reqwest::Client> {
    match make().build() {
        Ok(c) => Ok(c),
        Err(e) => {
            static WARNED: std::sync::Once = std::sync::Once::new();
            WARNED.call_once(|| {
                tracing::warn!(
                    "no CA certificates on this system ({e}); https:// addresses cannot be \
                     reached until the ca-certificates package is installed"
                )
            });
            make().tls_certs_only([]).build()
        }
    }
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
        .route("/api/v1/storage/health", get(health::get))
        .route("/api/v1/storage/trend", get(history::trends))
        .route("/api/v1/services", get(services::list))
        .route("/api/v1/services/{name}/restart", post(services::restart))
        .route("/api/v1/containers", get(docker::list))
        .route("/api/v1/remote", get(remote::status).post(remote::connect))
        .route("/api/v1/dashboard-apps/homepage", get(docker::homepage_preview))
        .route("/api/v1/containers/{id}", get(docker::inspect))
        .route("/api/v1/containers/{id}/stats", get(docker::stats))
        .route("/api/v1/containers/{id}/logs", get(docker::logs))
        .route("/api/v1/containers/{id}/exec", get(docker::exec))
        .route("/api/v1/containers/{id}/{action}", post(docker::action))
        .route("/api/v1/shell", get(shell::host_shell))
        .route("/api/v1/power/{action}", post(power::power))
        .route("/api/v1/network", get(discovery::get_map))
        .route("/api/v1/network/scan", post(discovery::start_scan))
        .route("/api/v1/wake", post(wake::wake_here))
        .merge(manage::routes())
        .merge(plugins::api::routes())
        .merge(backup::api::agent_routes())
        .merge(selfupdate::agent_routes())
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
            .route("/api/nodes/invite", post(nodes::invite))
            .route("/api/nodes/{id}", delete(nodes::remove))
            .route("/api/setup/guide", post(setup::set_guide))
            .route("/api/account", get(accounts::get))
            .route("/api/account/password", post(accounts::change_password))
            .route("/api/account/2fa/setup", post(accounts::two_factor_setup))
            .route("/api/account/2fa/enable", post(accounts::two_factor_enable))
            .route("/api/account/2fa/disable", post(accounts::two_factor_disable))
            .route("/api/account/2fa/recovery", post(accounts::new_recovery_codes))
            .route(
                "/api/account/sessions/revoke-others",
                post(accounts::revoke_other_sessions),
            )
            .route("/api/account/sessions/{id}", delete(accounts::revoke_session))
            .route("/api/users", get(accounts::list).post(accounts::create))
            .route("/api/users/{id}", put(accounts::edit).delete(accounts::remove))
            .route("/api/users/{id}/reset-2fa", post(accounts::reset_two_factor))
            .route("/api/users/{id}/sign-out", post(accounts::sign_out))
            .route("/api/ups", get(ups::get).put(ups::put))
            .route("/api/ups/test", post(ups::test))
            .route("/api/push", get(push::get).post(push::add))
            .route("/api/push/{id}", delete(push::remove))
            .route("/api/keys", get(apikeys::list).post(apikeys::create))
            .route("/api/keys/{id}", delete(apikeys::remove))
            .route("/api/audit", get(audit::list))
            .route("/api/install", get(install_info))
            .merge(monitor::api::routes())
            .merge(cron::admin_routes())
            .merge(wake::routes())
            .merge(alerts::routes())
            .route("/api/report", any(report::api))
            .merge(backup::api::hub_routes())
            .merge(database_browser::routes())
            .merge(service_passport::routes())
            .merge(manage::hub_routes())
            .merge(selfupdate::hub_routes())
            .route("/api/dashboard", get(dashboard::get).put(dashboard::put))
            .route("/api/dashboard/icon", get(dashboard::icon))
            .route("/api/dashboard/icons", get(dashboard::catalog))
            .route("/api/dashboard/ping", post(dashboard::ping))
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
            .route("/api/auth/login/2fa", post(auth::login_2fa))
            .route("/api/auth/logout", post(auth::logout))
            .route("/api/auth/me", get(auth::me))
            .route("/api/join", post(nodes::join))
            .route("/api/setup", get(setup::status))
            .route("/api/setup/password", post(setup::set_password))
            .merge(monitor::api::public_routes())
            .merge(cron::report_routes())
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
        // Install script and release archives for machines being added. No login: the machine
        // fetching them has none, and they hold no secrets (allow_from still applies).
        let dist = &state.cfg.panel.dist_dir;
        let downloads = Router::new()
            .route_service("/install.sh", ServeFile::new(dist.join("install.sh")))
            .nest_service("/dist", ServeDir::new(dist))
            .layer(middleware::from_fn(no_cache));
        app = app
            .merge(hub.layer(api_compression()))
            .merge(downloads)
            .fallback_service(spa);
    }

    // Outermost first: drop disallowed addresses, then cross-site requests, then add headers,
    // then record changes in the audit log.
    app.layer(middleware::from_fn_with_state(state.clone(), audit::record_changes))
        .layer(middleware::from_fn_with_state(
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

async fn no_cache(req: Request, next: middleware::Next) -> Response {
    let mut res = next.run(req).await;
    res.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    res
}

/// What the hub can hand out to a new machine: prebuilt archives per CPU type, and whether a
/// source archive is there to build from on a CPU type without one.
async fn install_info(State(state): State<AppState>) -> Json<Value> {
    let dir = state.cfg.panel.dist_dir.clone();
    let (arches, source, script) = tokio::task::spawn_blocking(move || {
        let mut arches: Vec<String> = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().into_string().ok()?;
                let arch = name.strip_prefix("nexus-linux-")?.strip_suffix(".tar.gz")?;
                Some(arch.to_owned())
            })
            .collect();
        arches.sort();
        (
            arches,
            dir.join("nexus-src.tar.gz").is_file(),
            dir.join("install.sh").is_file(),
        )
    })
    .await
    .unwrap_or_default();
    Json(json!({ "script": script, "arches": arches, "source": source }))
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
        "update": selfupdate::info_json(&state),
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
    /// "day", "week" or "month": recorded averages and peaks instead of the live points.
    range: Option<String>,
}

async fn system_history(State(state): State<AppState>, Query(q): Query<HistoryQuery>) -> Response {
    if let Some(name) = &q.range {
        return match history::range(&state, name).await {
            Some(r) => Json(r).into_response(),
            None => error::AppError::bad_request("range is day, week or month").into_response(),
        };
    }
    json_response(state.metrics.read().await.history_json(q.since.unwrap_or(0)))
}
