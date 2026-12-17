//! Credentials for private registries, used for pulls, update checks and compose deploys.
//! Stored in `data_dir/registries.json` (mode 0600). Passwords never leave the node again.

use std::path::{Path as FsPath, PathBuf};

use axum::{
    Json,
    extract::{Path, State},
};
use base64::Engine;
use bollard::auth::DockerCredentials;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::RwLock;

use crate::{
    AppState,
    error::{AppError, AppResult},
};

#[derive(Clone, Serialize, Deserialize)]
struct Registry {
    id: String,
    name: String,
    /// Host (and port) as it appears in image names, e.g. `ghcr.io`. `docker.io` for Docker Hub.
    server: String,
    username: String,
    password: String,
}

pub struct Registries {
    path: PathBuf,
    list: RwLock<Vec<Registry>>,
}

impl Registries {
    pub fn load(data_dir: &FsPath) -> anyhow::Result<Self> {
        let path = data_dir.join("registries.json");
        let list = match std::fs::read_to_string(&path) {
            Ok(s) => serde_json::from_str(&s)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e.into()),
        };
        Ok(Self {
            path,
            list: RwLock::new(list),
        })
    }

    async fn save(&self, list: &[Registry]) -> anyhow::Result<()> {
        let body = serde_json::to_vec_pretty(list)?;
        crate::manage::write_private(&self.path, &body).await
    }

    /// Credentials for the registry an image comes from, if one is stored.
    pub async fn creds_for_image(&self, image: &str) -> Option<DockerCredentials> {
        let host = registry_host(image);
        self.list
            .read()
            .await
            .iter()
            .find(|r| normalize_server(&r.server) == host)
            .map(|r| DockerCredentials {
                username: Some(r.username.clone()),
                password: Some(r.password.clone()),
                serveraddress: Some(server_address(&host)),
                ..Default::default()
            })
    }

    /// A `config.json` for the docker CLI with all stored logins merged into the user's own
    /// config, or `None` when there are no stored registries.
    pub async fn docker_config(&self) -> Option<Value> {
        let list = self.list.read().await;
        if list.is_empty() {
            return None;
        }
        let own = std::env::var_os("DOCKER_CONFIG")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".docker")))
            .and_then(|d| std::fs::read_to_string(d.join("config.json")).ok())
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .filter(Value::is_object)
            .unwrap_or_else(|| json!({}));
        let mut cfg = own;
        if !cfg.get("auths").is_some_and(Value::is_object) {
            cfg["auths"] = json!({});
        }
        for r in list.iter() {
            let host = normalize_server(&r.server);
            let auth = base64::engine::general_purpose::STANDARD.encode(format!("{}:{}", r.username, r.password));
            cfg["auths"][server_address(&host)] = json!({ "auth": auth });
        }
        Some(cfg)
    }
}

/// Registry host of an image reference: `ghcr.io/a/b:1` → `ghcr.io`, `nginx` → `docker.io`.
pub fn registry_host(image: &str) -> String {
    match image.split_once('/') {
        Some((first, _)) if first.contains('.') || first.contains(':') || first == "localhost" => {
            normalize_server(first)
        }
        _ => "docker.io".into(),
    }
}

fn normalize_server(s: &str) -> String {
    let s = s.trim();
    let s = s
        .strip_prefix("https://")
        .or_else(|| s.strip_prefix("http://"))
        .unwrap_or(s);
    let s = s.split('/').next().unwrap_or(s).to_ascii_lowercase();
    match s.as_str() {
        "" | "index.docker.io" | "registry-1.docker.io" | "hub.docker.com" | "registry.hub.docker.com" => {
            "docker.io".into()
        }
        _ => s,
    }
}

/// The key Docker uses for a registry in `auths` and `serveraddress`.
fn server_address(host: &str) -> String {
    if host == "docker.io" {
        "https://index.docker.io/v1/".into()
    } else {
        host.into()
    }
}

#[derive(Serialize)]
struct PublicRegistry<'a> {
    id: &'a str,
    name: &'a str,
    server: &'a str,
    username: &'a str,
}

pub async fn list(State(state): State<AppState>) -> AppResult<Json<Value>> {
    crate::manage::docker(&state)?;
    let list = state.manage.registries.list.read().await;
    let out: Vec<PublicRegistry> = list
        .iter()
        .map(|r| PublicRegistry {
            id: &r.id,
            name: &r.name,
            server: &r.server,
            username: &r.username,
        })
        .collect();
    Ok(Json(json!(out)))
}

#[derive(Deserialize)]
pub struct RegistryInput {
    name: Option<String>,
    server: String,
    username: String,
    /// Left out when editing keeps the stored password.
    password: Option<String>,
}

fn check(input: &RegistryInput) -> AppResult<()> {
    let server = normalize_server(&input.server);
    if server.is_empty() || server.len() > 253 || server.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(AppError::bad_request("Enter the registry's host, like ghcr.io"));
    }
    if input.username.trim().is_empty() || input.username.len() > 256 {
        return Err(AppError::bad_request("Enter a user name"));
    }
    if input.password.as_ref().is_some_and(|p| p.len() > 8192) {
        return Err(AppError::bad_request("password or token is too long"));
    }
    Ok(())
}

pub async fn add(State(state): State<AppState>, Json(input): Json<RegistryInput>) -> AppResult<Json<Value>> {
    crate::manage::manage(&state)?;
    check(&input)?;
    let password = input
        .password
        .clone()
        .filter(|p| !p.is_empty())
        .ok_or_else(|| AppError::bad_request("Enter a password or access token"))?;
    let server = normalize_server(&input.server);
    let mut list = state.manage.registries.list.write().await;
    if list.iter().any(|r| normalize_server(&r.server) == server) {
        return Err(AppError::bad_request(format!(
            "{server} already has a login. Edit that one instead."
        )));
    }
    let mut b = [0u8; 6];
    rand::fill(&mut b);
    let reg = Registry {
        id: hex::encode(b),
        name: input
            .name
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| server.clone()),
        server,
        username: input.username.trim().into(),
        password,
    };
    let id = reg.id.clone();
    list.push(reg);
    state.manage.registries.save(&list).await?;
    tracing::info!(registry = %id, "registry login added");
    Ok(Json(json!({ "id": id })))
}

pub async fn update(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(input): Json<RegistryInput>,
) -> AppResult<Json<Value>> {
    crate::manage::manage(&state)?;
    check(&input)?;
    let mut list = state.manage.registries.list.write().await;
    let reg = list
        .iter_mut()
        .find(|r| r.id == id)
        .ok_or_else(|| AppError::not_found("no such registry"))?;
    reg.server = normalize_server(&input.server);
    reg.username = input.username.trim().into();
    if let Some(n) = input.name.filter(|n| !n.trim().is_empty()) {
        reg.name = n;
    }
    if let Some(p) = input.password.filter(|p| !p.is_empty()) {
        reg.password = p;
    }
    state.manage.registries.save(&list).await?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn remove(State(state): State<AppState>, Path(id): Path<String>) -> AppResult<Json<Value>> {
    crate::manage::manage(&state)?;
    let mut list = state.manage.registries.list.write().await;
    let before = list.len();
    list.retain(|r| r.id != id);
    if list.len() == before {
        return Err(AppError::not_found("no such registry"));
    }
    state.manage.registries.save(&list).await?;
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_registry_host() {
        assert_eq!(registry_host("nginx"), "docker.io");
        assert_eq!(registry_host("nginx:1.27"), "docker.io");
        assert_eq!(registry_host("library/nginx"), "docker.io");
        assert_eq!(registry_host("linuxserver/plex:latest"), "docker.io");
        assert_eq!(registry_host("ghcr.io/home-assistant/home-assistant:stable"), "ghcr.io");
        assert_eq!(registry_host("localhost:5000/app"), "localhost:5000");
        assert_eq!(
            registry_host("registry.example.com:443/team/app"),
            "registry.example.com:443"
        );
    }

    #[test]
    fn normalizes_servers() {
        assert_eq!(normalize_server("https://index.docker.io/v1/"), "docker.io");
        assert_eq!(normalize_server("GHCR.io/"), "ghcr.io");
        assert_eq!(server_address("docker.io"), "https://index.docker.io/v1/");
    }
}
