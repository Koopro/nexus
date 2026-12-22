//! Small helpers for the Apps page, so installing an app needs no knowledge of ports or paths:
//! a port that is free, and the folders on this machine to pick from. The apps themselves are
//! ordinary compose stacks, built by the panel (panel/app/utils/appCatalog.ts).

use std::path::{Component, Path, PathBuf};

use axum::{
    Json,
    extract::{Query, State},
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{manage, own_container_id};
use crate::{
    AppState,
    error::{AppError, AppResult},
    remote::Exposure,
};

/// Most folders listed at once.
const MAX_FOLDERS: usize = 500;
/// Folders of the system itself at the top level; nobody's films are in there.
const SYSTEM: &[&str] = &[
    "bin", "boot", "dev", "etc", "lib", "lib32", "lib64", "libx32", "nix", "proc", "root", "run", "sbin", "snap",
    "sys", "tmp", "usr", "var",
];

#[derive(Deserialize)]
pub struct PortQuery {
    want: u16,
}

/// `GET /api/v1/apps/port?want=8096`: that port, or the next one nothing uses.
pub async fn free_port(State(state): State<AppState>, Query(q): Query<PortQuery>) -> AppResult<Json<Value>> {
    let d = manage(&state)?;
    // Published ports, also of containers this process can't see through its own network.
    let used: Vec<u16> = d
        .list_containers(None::<bollard::query_parameters::ListContainersOptions>)
        .await?
        .into_iter()
        .flat_map(|c| c.ports.unwrap_or_default())
        .filter_map(|p| p.public_port)
        .collect();
    let first = q.want.max(1024);
    for port in first..=first.saturating_add(200) {
        if !used.contains(&port) && tokio::net::TcpListener::bind(("0.0.0.0", port)).await.is_ok() {
            // Some apps only answer to addresses they were told about.
            let mut addresses = crate::discovery::own_addresses();
            addresses.extend(crate::remote::tailscale_ip());
            // On a rented server, Docker would publish an app to the whole internet.
            let (bind, open) = match crate::remote::exposure(&state) {
                Exposure::Home => (None, false),
                Exposure::Tailnet(ip) => (Some(ip), false),
                Exposure::Open => (None, true),
            };
            return Ok(Json(
                json!({ "port": port, "addresses": addresses, "bind": bind, "open": open }),
            ));
        }
    }
    Err(AppError::unavailable("No free port found near the usual one"))
}

#[derive(Deserialize)]
pub struct FolderQuery {
    #[serde(default)]
    path: String,
}

/// `GET /api/v1/apps/folders?path=/mnt`: the folders in there. Names only, no files.
pub async fn folders(State(state): State<AppState>, Query(q): Query<FolderQuery>) -> AppResult<Json<Value>> {
    manage(&state)?;
    // In a container the machine's own files are under /host (see compose.yaml).
    let root = if own_container_id().is_some() {
        let host = Path::new("/host");
        if !host.is_dir() {
            return Err(AppError::unavailable(
                "Nexus runs in a container and can't see folders here",
            ));
        }
        host
    } else {
        Path::new("/")
    };
    let path = clean(&q.path)?;
    let names = tokio::task::spawn_blocking({
        let path = path.clone();
        move || list(root, &path)
    })
    .await
    .map_err(anyhow::Error::from)??;
    Ok(Json(json!({ "path": path, "folders": names })))
}

/// An absolute path without `..`; empty means `/`.
fn clean(p: &str) -> AppResult<PathBuf> {
    let p = if p.is_empty() { "/" } else { p };
    let path = Path::new(p);
    if !path.is_absolute()
        || path
            .components()
            .any(|c| !matches!(c, Component::RootDir | Component::Normal(_)))
    {
        return Err(AppError::bad_request("not a full folder path"));
    }
    Ok(path.components().collect())
}

fn list(root: &Path, path: &Path) -> AppResult<Vec<String>> {
    let gone = || AppError::not_found("That folder can't be opened");
    let rel = path.strip_prefix("/").unwrap_or(path);
    let top = rel.as_os_str().is_empty();
    if let Some(Component::Normal(first)) = rel.components().next()
        && SYSTEM.iter().any(|s| first == *s)
    {
        return Err(gone());
    }
    // A link in the path could lead out of `root`, or into a system folder.
    let real = root.join(rel).canonicalize().map_err(|_| gone())?;
    if real != root.join(rel) {
        return Err(gone());
    }
    let mut names: Vec<String> = std::fs::read_dir(&real)
        .map_err(|_| gone())?
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| {
            !n.starts_with('.')
                && n != "lost+found"
                && !(top && (SYSTEM.contains(&n.as_str()) || n.ends_with(".usr-is-merged")))
        })
        .take(MAX_FOLDERS)
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_absolute_paths() {
        assert_eq!(clean("").unwrap(), Path::new("/"));
        assert_eq!(clean("/mnt/media/").unwrap(), Path::new("/mnt/media"));
        assert!(clean("mnt").is_err());
        assert!(clean("/mnt/../etc").is_err());
    }

    #[test]
    fn lists_folders_and_stays_inside() {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("nexus-apps-{}", uuid::Uuid::new_v4()));
        for d in ["mnt/Films", "mnt/music", "mnt/.hidden", "etc/secret", "home"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        std::fs::write(root.join("mnt/file.txt"), "x").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("/", root.join("mnt/out")).unwrap();
        assert_eq!(list(&root, Path::new("/")).unwrap(), ["home", "mnt"]);
        assert_eq!(list(&root, Path::new("/mnt")).unwrap(), ["Films", "music"]);
        assert!(list(&root, Path::new("/etc")).is_err());
        assert!(list(&root, Path::new("/mnt/out")).is_err());
        assert!(list(&root, Path::new("/nope")).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }
}
