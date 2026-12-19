//! Making and restoring archives on the machine that holds the data.
//!
//! One run writes one `.tar.gz`:
//!
//! ```text
//! manifest.json            what is inside, from which machine, when
//! volumes/<name>/...       a Docker volume's files
//! stacks/<name>/...        a compose stack's folder
//! paths/<abs path>/...     files and folders, e.g. paths/etc/nginx/nginx.conf
//! nexus/nexus.toml         Nexus's config
//! nexus/data/...           Nexus's data folder
//! ```
//!
//! Volumes are read through Docker's archive API from a helper container that is created but
//! never started, so no extra image or root access to /var/lib/docker is needed.

use std::{
    collections::HashMap,
    fs,
    io::{self, BufWriter, Write},
    path::{Component, Path, PathBuf},
    sync::{Arc, Mutex},
};

use anyhow::{Context, anyhow, bail};
use bollard::{
    Docker,
    models::{ContainerCreateBody, HostConfig, VolumeCreateRequest},
    query_parameters::{
        CreateContainerOptions, DownloadFromContainerOptions, ListContainersOptions, ListImagesOptions,
        RemoveContainerOptions, StartContainerOptions, StopContainerOptions, UploadToContainerOptions,
    },
};
use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use futures_util::StreamExt;
use serde_json::{Value, json};

use super::{
    dest,
    model::{Archive, Destination, Item, RestoreSpec, Spec, archive_name, valid_archive_name},
};
use crate::{AppState, manage::JobLog};

const VOL_MOUNT: &str = "/nexus-vol";

/// Where archives are put together and unpacked: `data_dir/backups/tmp`.
pub fn scratch(state: &AppState) -> PathBuf {
    state.cfg.data_dir.join("backups").join("tmp")
}

fn now() -> i64 {
    jiff::Timestamp::now().as_second()
}

type Tar = tar::Builder<GzEncoder<BufWriter<fs::File>>>;

/// Runs a backup and returns `{ file, size, host_key, warnings, items }`.
pub async fn run(state: &AppState, spec: &Spec, log: &JobLog) -> anyhow::Result<Value> {
    let dir = scratch(state);
    tokio::fs::create_dir_all(&dir).await?;
    let started = now();
    let name = archive_name(&spec.prefix, started);
    let path = dir.join(&name);
    log.line(format!("Backup \"{}\" on {}", spec.plan, state.cfg.display_name()));

    // Check the destination first: no point copying gigabytes for a share that is not there.
    let (session, host_key) = dest::open(&spec.destination, &dir, log).await?;
    let result = async {
        let mut warnings = Vec::new();
        let stopped = if spec.stop_containers {
            stop_users(state, &spec.items, log).await
        } else {
            Vec::new()
        };
        let built = build(state, spec, &path, &mut warnings, log).await;
        start_again(state, &stopped, log).await;
        built?;

        let size = tokio::fs::metadata(&path).await?.len();
        if let Some(free) = session.free_space().await
            && free < size
        {
            bail!(
                "not enough space at the destination ({} free, archive is {})",
                human_bytes(free),
                human_bytes(size)
            );
        }
        log.line(format!("Uploading {name} ({})", human_bytes(size)));
        session.put(&path, &name).await?;
        log.line(format!("Saved to {}", spec.destination.describe()));
        let deleted = prune(&session, spec, &name, log).await;
        if let Err(e) = deleted {
            warnings.push(format!("old archives were not cleaned up: {e:#}"));
        }
        anyhow::Ok(json!({
            "file": name,
            "size": size,
            "host_key": host_key,
            "warnings": warnings,
            "items": spec.items,
        }))
    }
    .await;
    session.close().await;
    let _ = tokio::fs::remove_file(&path).await;
    if let Ok(v) = &result {
        for w in v["warnings"].as_array().into_iter().flatten() {
            log.line(format!("Warning: {}", w.as_str().unwrap_or_default()));
        }
        log.line(format!("Done in {} s", now() - started));
    }
    result
}

async fn build(
    state: &AppState,
    spec: &Spec,
    path: &Path,
    warnings: &mut Vec<String>,
    log: &JobLog,
) -> anyhow::Result<()> {
    let file = fs::File::create(path).with_context(|| format!("cannot create {}", path.display()))?;
    let mut tar = tar::Builder::new(GzEncoder::new(
        BufWriter::with_capacity(1 << 20, file),
        Compression::fast(),
    ));
    tar.follow_symlinks(false);
    let manifest = json!({
        "format": 1,
        "plan": spec.plan,
        "machine": state.cfg.display_name(),
        "nexus": crate::VERSION,
        "created": now(),
        "items": spec.items,
    });
    append_bytes(&mut tar, "manifest.json", &serde_json::to_vec_pretty(&manifest)?)?;
    let tar = Arc::new(Mutex::new(Some(tar)));

    for item in &spec.items {
        log.line(format!("Adding {}", item.label()));
        match item {
            Item::Volume { name } => {
                let d = docker(state)?;
                volume_into(d, name, &tar, &scratch(state))
                    .await
                    .with_context(|| format!("volume {name}"))?;
            }
            Item::Stack { name } => {
                let src = stack_dir(state, name).await.ok_or_else(|| {
                    anyhow!("stack {name} not found (neither managed by Nexus nor running with compose)")
                })?;
                let prefix = format!("stacks/{name}");
                warnings.extend(blocking_tree(&tar, src, prefix, vec![]).await?);
            }
            Item::Path { path } => {
                let src = PathBuf::from(path);
                if tokio::fs::symlink_metadata(&src).await.is_err() {
                    bail!("{path} does not exist on this machine");
                }
                let prefix = format!("paths{path}");
                warnings.extend(blocking_tree(&tar, src, prefix, vec![]).await?);
            }
            Item::Nexus => {
                let cfg = state.backups.config_path.clone();
                let data = state.cfg.data_dir.clone();
                let skip = vec![scratch(state)];
                let t = tar.clone();
                tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
                    let mut g = t.lock().unwrap();
                    let tar = g.as_mut().unwrap();
                    if cfg.is_file() {
                        tar.append_path_with_name(&cfg, "nexus/nexus.toml")?;
                    }
                    Ok(())
                })
                .await??;
                warnings.extend(blocking_tree(&tar, data, "nexus/data".into(), skip).await?);
            }
        }
    }

    let t = tar.clone();
    tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
        let tar = t.lock().unwrap().take().unwrap();
        let gz = tar.into_inner()?;
        let buf = gz.finish()?;
        let file = buf.into_inner().map_err(|e| e.into_error())?;
        file.sync_all()?;
        Ok(())
    })
    .await??;
    Ok(())
}

fn append_bytes(tar: &mut Tar, name: &str, body: &[u8]) -> io::Result<()> {
    let mut h = tar::Header::new_gnu();
    h.set_size(body.len() as u64);
    h.set_mode(0o600);
    h.set_mtime(now().max(0) as u64);
    tar.append_data(&mut h, name, body)
}

async fn blocking_tree(
    tar: &Arc<Mutex<Option<Tar>>>,
    src: PathBuf,
    prefix: String,
    skip: Vec<PathBuf>,
) -> anyhow::Result<Vec<String>> {
    let t = tar.clone();
    tokio::task::spawn_blocking(move || {
        let mut g = t.lock().unwrap();
        let tar = g.as_mut().unwrap();
        let mut warnings = Vec::new();
        append_tree(tar, &src, Path::new(&prefix), &skip, &mut warnings)?;
        Ok(warnings)
    })
    .await?
}

/// Adds a file or folder. Unreadable entries become warnings; a failing archive is an error.
fn append_tree(tar: &mut Tar, src: &Path, name: &Path, skip: &[PathBuf], warnings: &mut Vec<String>) -> io::Result<()> {
    if skip.iter().any(|s| s == src) {
        return Ok(());
    }
    let meta = match fs::symlink_metadata(src) {
        Ok(m) => m,
        Err(e) => {
            warnings.push(format!("{}: {e}", src.display()));
            return Ok(());
        }
    };
    let ft = meta.file_type();
    if ft.is_dir() {
        tar.append_dir(name, src)?;
        let mut entries: Vec<_> = match fs::read_dir(src) {
            Ok(rd) => rd.flatten().collect(),
            Err(e) => {
                warnings.push(format!("{}: {e}", src.display()));
                return Ok(());
            }
        };
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            append_tree(tar, &e.path(), &name.join(e.file_name()), skip, warnings)?;
        }
    } else if ft.is_file() || ft.is_symlink() {
        if ft.is_symlink() {
            tar.append_path_with_name(src, name)?;
        } else {
            match fs::File::open(src) {
                Ok(mut f) => tar.append_file(name, &mut f)?,
                Err(e) => warnings.push(format!("{}: {e}", src.display())),
            }
        }
    }
    // Sockets, pipes and devices are skipped: they cannot be restored as data.
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Docker helpers

fn docker(state: &AppState) -> anyhow::Result<&Docker> {
    state
        .docker
        .as_ref()
        .ok_or_else(|| anyhow!("Docker is not reachable on this machine"))
}

/// Containers that use one of the items (by volume or compose project).
async fn users(d: &Docker, items: &[Item]) -> anyhow::Result<Vec<(String, String, bool)>> {
    let mut out: Vec<(String, String, bool)> = Vec::new();
    for item in items {
        let filter = match item {
            Item::Volume { name } => ("volume", name.clone()),
            Item::Stack { name } => ("label", format!("com.docker.compose.project={name}")),
            _ => continue,
        };
        let list = d
            .list_containers(Some(ListContainersOptions {
                all: true,
                filters: Some(HashMap::from([(filter.0.to_string(), vec![filter.1])])),
                ..Default::default()
            }))
            .await?;
        for c in list {
            let id = c.id.unwrap_or_default();
            if out.iter().any(|(i, _, _)| *i == id) {
                continue;
            }
            let name = c
                .names
                .and_then(|n| n.first().cloned())
                .unwrap_or_default()
                .trim_start_matches('/')
                .to_string();
            let running = c.state.map(|s| s.to_string() == "running").unwrap_or(false);
            out.push((id, name, running));
        }
    }
    Ok(out)
}

/// Stops running containers that use the items. Never stops Nexus itself.
async fn stop_users(state: &AppState, items: &[Item], log: &JobLog) -> Vec<String> {
    let Some(d) = state.docker.as_ref() else {
        return vec![];
    };
    let own = std::env::var("HOSTNAME").unwrap_or_default();
    let mut stopped = Vec::new();
    for (id, name, running) in users(d, items).await.unwrap_or_default() {
        if !running || (!own.is_empty() && id.starts_with(&own)) {
            continue;
        }
        log.line(format!("Stopping {name}"));
        match d
            .stop_container(
                &id,
                Some(StopContainerOptions {
                    t: Some(30),
                    signal: None,
                }),
            )
            .await
        {
            Ok(_) => stopped.push(id),
            Err(e) => log.line(format!("Could not stop {name}: {e}")),
        }
    }
    state.docker_cache.invalidate_list().await;
    stopped
}

async fn start_again(state: &AppState, ids: &[String], log: &JobLog) {
    let Some(d) = state.docker.as_ref() else {
        return;
    };
    for id in ids {
        if let Err(e) = d.start_container(id, None::<StartContainerOptions>).await {
            log.line(format!("Could not start {} again: {e}", &id[..12.min(id.len())]));
        }
    }
    if !ids.is_empty() {
        log.line(format!("Started {} container(s) again", ids.len()));
        state.docker_cache.invalidate_list().await;
    }
}

/// Any local image will do for a helper that is never started; prefer one already used with
/// the volume.
async fn helper_image(d: &Docker, volume: &str) -> anyhow::Result<String> {
    let users = d
        .list_containers(Some(ListContainersOptions {
            all: true,
            filters: Some(HashMap::from([("volume".to_string(), vec![volume.to_string()])])),
            ..Default::default()
        }))
        .await?;
    if let Some(img) = users.into_iter().find_map(|c| c.image_id.filter(|i| !i.is_empty())) {
        return Ok(img);
    }
    let images = d.list_images(None::<ListImagesOptions>).await?;
    images.into_iter().min_by_key(|i| i.size).map(|i| i.id).ok_or_else(|| {
        anyhow!("no Docker image on this machine to copy the volume with; pull any small image (e.g. busybox) once")
    })
}

/// A stopped container with the volume mounted, removed when dropped through [`Helper::remove`].
struct Helper<'a> {
    d: &'a Docker,
    id: String,
}

impl<'a> Helper<'a> {
    async fn new(d: &'a Docker, volume: &str) -> anyhow::Result<Self> {
        let image = helper_image(d, volume).await?;
        let mut b = [0u8; 4];
        rand::fill(&mut b);
        let created = d
            .create_container(
                Some(CreateContainerOptions {
                    name: Some(format!("nexus-backup-{}", hex::encode(b))),
                    ..Default::default()
                }),
                ContainerCreateBody {
                    image: Some(image),
                    entrypoint: Some(vec!["/nexus-never-started".into()]),
                    cmd: Some(vec![]),
                    labels: Some(HashMap::from([("nexus.helper".into(), "backup".into())])),
                    host_config: Some(HostConfig {
                        binds: Some(vec![format!("{volume}:{VOL_MOUNT}")]),
                        network_mode: Some("none".into()),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            )
            .await?;
        Ok(Self { d, id: created.id })
    }

    async fn remove(self) {
        let _ = self
            .d
            .remove_container(
                &self.id,
                Some(RemoveContainerOptions {
                    force: true,
                    v: true,
                    ..Default::default()
                }),
            )
            .await;
    }
}

async fn volume_into(d: &Docker, volume: &str, tar: &Arc<Mutex<Option<Tar>>>, scratch: &Path) -> anyhow::Result<()> {
    d.inspect_volume(volume)
        .await
        .map_err(|_| anyhow!("volume {volume} does not exist"))?;
    let helper = Helper::new(d, volume).await?;
    let tmp = scratch.join(format!("{}.vol.tar", helper.id));
    let res = async {
        let mut out = tokio::fs::File::create(&tmp).await?;
        let mut stream = d.download_from_container(
            &helper.id,
            Some(DownloadFromContainerOptions {
                path: format!("{VOL_MOUNT}/."),
            }),
        );
        while let Some(chunk) = stream.next().await {
            tokio::io::AsyncWriteExt::write_all(&mut out, &chunk?).await?;
        }
        tokio::io::AsyncWriteExt::flush(&mut out).await?;
        drop(out);
        let t = tar.clone();
        let tmp2 = tmp.clone();
        let prefix = format!("volumes/{volume}");
        tokio::task::spawn_blocking(move || {
            let mut g = t.lock().unwrap();
            rewrap(&tmp2, g.as_mut().unwrap(), &prefix)
        })
        .await??;
        anyhow::Ok(())
    }
    .await;
    helper.remove().await;
    let _ = tokio::fs::remove_file(&tmp).await;
    res
}

/// Copies entries of a Docker archive (`./...`) into ours under `prefix`.
fn rewrap(src: &Path, tar: &mut Tar, prefix: &str) -> anyhow::Result<()> {
    let mut a = tar::Archive::new(fs::File::open(src)?);
    for entry in a.entries()? {
        let mut e = entry?;
        let Some(rel) = clean_rel(&e.path()?) else { continue };
        let path = if rel.as_os_str().is_empty() {
            PathBuf::from(prefix)
        } else {
            Path::new(prefix).join(&rel)
        };
        let mut h = e.header().clone();
        match h.entry_type() {
            tar::EntryType::Symlink => {
                let target = e.link_name()?.unwrap_or_default().into_owned();
                tar.append_link(&mut h, &path, target)?;
            }
            tar::EntryType::Link => {
                let target = e.link_name()?.unwrap_or_default().into_owned();
                let Some(t) = clean_rel(&target) else { continue };
                tar.append_link(&mut h, &path, Path::new(prefix).join(t))?;
            }
            _ => tar.append_data(&mut h, &path, &mut e)?,
        }
    }
    Ok(())
}

/// A path inside an archive without `.`, `..` or a leading `/`. `None` if it climbs out.
fn clean_rel(p: &Path) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::Normal(s) => out.push(s),
            Component::CurDir | Component::RootDir => {}
            Component::ParentDir | Component::Prefix(_) => return None,
        }
    }
    Some(out)
}

/// The folder of a stack: Nexus's own, or the working dir compose recorded on its containers.
async fn stack_dir(state: &AppState, name: &str) -> Option<PathBuf> {
    let own = state.cfg.data_dir.join("stacks").join(name);
    if own.is_dir() {
        return Some(own);
    }
    let d = state.docker.as_ref()?;
    let list = d
        .list_containers(Some(ListContainersOptions {
            all: true,
            filters: Some(HashMap::from([(
                "label".to_string(),
                vec![format!("com.docker.compose.project={name}")],
            )])),
            ..Default::default()
        }))
        .await
        .ok()?;
    list.into_iter()
        .find_map(|c| c.labels?.get("com.docker.compose.project.working_dir").cloned())
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
}

// ---------------------------------------------------------------------------------------------
// Retention, listing, testing

async fn prune(session: &dest::Session, spec: &Spec, newest: &str, log: &JobLog) -> anyhow::Result<()> {
    let r = &spec.retention;
    if r.keep_last == 0 && r.keep_days == 0 {
        return Ok(());
    }
    let list = session.list(&spec.prefix).await?;
    let cutoff = now() - i64::from(r.keep_days) * 86_400;
    for (i, a) in list.iter().enumerate() {
        if a.name == newest || i == 0 {
            continue;
        }
        let too_many = r.keep_last > 0 && i >= r.keep_last as usize;
        let too_old = r.keep_days > 0 && a.time < cutoff;
        if too_many || too_old {
            log.line(format!("Deleting old archive {}", a.name));
            session.delete(&a.name).await?;
        }
    }
    Ok(())
}

pub async fn list(
    state: &AppState,
    destination: &Destination,
    prefix: &str,
) -> anyhow::Result<(Vec<Archive>, Option<u64>)> {
    let dir = scratch(state);
    tokio::fs::create_dir_all(&dir).await?;
    let (s, _) = dest::open(destination, &dir, &JobLog::sink()).await?;
    let res = s.list(prefix).await;
    let free = s.free_space().await;
    s.close().await;
    Ok((res?, free))
}

/// Opens the destination and writes, reads back and deletes a small file.
pub async fn test(state: &AppState, destination: &Destination) -> anyhow::Result<Value> {
    let dir = scratch(state);
    tokio::fs::create_dir_all(&dir).await?;
    let (s, host_key) = dest::open(destination, &dir, &JobLog::sink()).await?;
    let res = async {
        let probe = dir.join(format!("probe-{}", now()));
        tokio::fs::write(&probe, b"nexus backup test\n").await?;
        let name = ".nexus-write-test";
        let put = s.put(&probe, name).await;
        let _ = tokio::fs::remove_file(&probe).await;
        put?;
        s.delete(name).await.context("could write, but not delete")?;
        anyhow::Ok(s.free_space().await)
    }
    .await;
    s.close().await;
    let free = res?;
    Ok(json!({ "ok": true, "host_key": host_key, "free": free }))
}

// ---------------------------------------------------------------------------------------------
// Restore

pub async fn restore(state: &AppState, spec: &RestoreSpec, log: &JobLog) -> anyhow::Result<Value> {
    if !valid_archive_name(&spec.file) {
        bail!("invalid archive name");
    }
    let dir = scratch(state);
    tokio::fs::create_dir_all(&dir).await?;
    let local = dir.join(format!("restore-{}", spec.file));
    let (session, _) = dest::open(&spec.destination, &dir, log).await?;
    log.line(format!("Downloading {}", spec.file));
    let got = session.get(&spec.file, &local).await;
    session.close().await;
    got?;
    let res = restore_from(state, spec, &local, log).await;
    let _ = tokio::fs::remove_file(&local).await;
    res?;
    log.line("Restore finished");
    Ok(json!({ "ok": true }))
}

async fn restore_from(state: &AppState, spec: &RestoreSpec, archive: &Path, log: &JobLog) -> anyhow::Result<()> {
    let volumes: Vec<Item> = spec
        .items
        .iter()
        .filter(|r| matches!(r.item, Item::Volume { .. } | Item::Stack { .. }))
        .map(|r| match (&r.item, r.target.is_empty()) {
            (Item::Volume { .. }, false) => Item::Volume { name: r.target.clone() },
            (i, _) => i.clone(),
        })
        .collect();
    let stopped = if spec.stop_containers {
        stop_users(state, &volumes, log).await
    } else {
        Vec::new()
    };
    let res = async {
        for r in &spec.items {
            match &r.item {
                Item::Volume { name } => {
                    let target = if r.target.is_empty() {
                        name.clone()
                    } else {
                        r.target.trim().to_string()
                    };
                    if target.is_empty() || target.contains('/') {
                        bail!("invalid volume name {target}");
                    }
                    log.line(format!("Restoring volume {name} into {target}"));
                    restore_volume(state, archive, name, &target).await?;
                }
                Item::Stack { name } => {
                    let to = match r.target.trim() {
                        "" => state.cfg.data_dir.join("stacks").join(name),
                        t => PathBuf::from(t),
                    };
                    log.line(format!("Restoring stack {name} into {}", to.display()));
                    let n = extract(archive, &format!("stacks/{name}"), &to).await?;
                    log.line(format!("{n} files. Deploy the stack again to use them."));
                }
                Item::Path { path } => {
                    let to = match r.target.trim() {
                        "" => PathBuf::from(path),
                        t => Path::new(t).join(path.trim_start_matches('/')),
                    };
                    log.line(format!("Restoring {path} into {}", to.display()));
                    let n = extract(archive, &format!("paths{path}"), &to).await?;
                    log.line(format!("{n} files"));
                }
                Item::Nexus => {
                    let (cfg, data) = match r.target.trim() {
                        "" => (state.backups.config_path.clone(), state.cfg.data_dir.clone()),
                        t => (Path::new(t).join("nexus.toml"), Path::new(t).join("data")),
                    };
                    log.line(format!("Restoring Nexus settings into {}", data.display()));
                    let (stage_archive, stage_cfg) = (archive.to_path_buf(), cfg.clone());
                    let staged =
                        tokio::task::spawn_blocking(move || stage_nexus_config(&stage_archive, &stage_cfg)).await??;
                    let n = extract(archive, "nexus/data", &data).await?;
                    install_nexus_config(&staged, &cfg).await?;
                    log.line(format!("{n} files. Restart Nexus to load them."));
                }
            }
        }
        anyhow::Ok(())
    }
    .await;
    start_again(state, &stopped, log).await;
    res
}

/// Configuration may contain secrets. Stage only a regular file, in a private directory on the
/// destination filesystem, so replacing the live file is atomic and never follows an archive link.
struct StagedConfig {
    dir: PathBuf,
    file: PathBuf,
}

impl Drop for StagedConfig {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.file);
        let _ = fs::remove_dir(&self.dir);
    }
}

async fn install_nexus_config(staged: &StagedConfig, target: &Path) -> anyhow::Result<()> {
    tokio::fs::rename(&staged.file, target)
        .await
        .context("could not replace nexus.toml; Nexus data files may already have been restored")
}

fn stage_nexus_config(archive: &Path, target: &Path) -> anyhow::Result<StagedConfig> {
    const CONFIG_LIMIT: u64 = 1024 * 1024;
    let parent = target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    if fs::symlink_metadata(target).is_ok_and(|m| m.is_dir()) {
        bail!("nexus.toml target is a directory");
    }
    fs::create_dir_all(parent)?;
    let dir = parent.join(format!(".nexus-restore-{}", uuid::Uuid::new_v4()));
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(&dir).context("could not stage nexus.toml")?;
    let staged = StagedConfig {
        file: dir.join("nexus.toml"),
        dir,
    };

    let mut tar = tar::Archive::new(GzDecoder::new(io::BufReader::new(fs::File::open(archive)?)));
    let mut found = false;
    for entry in tar.entries()? {
        let mut entry = entry?;
        if entry.path()?.as_ref() != Path::new("nexus/nexus.toml") {
            continue;
        }
        if found || !entry.header().entry_type().is_file() || entry.size() > CONFIG_LIMIT {
            bail!("archive must contain one regular nexus.toml no larger than 1 MiB");
        }
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&staged.file)?;
        if io::copy(&mut entry, &mut file)? != entry.size() {
            bail!("archive contains an incomplete nexus.toml");
        }
        file.sync_all()?;
        found = true;
    }
    if !found {
        bail!("archive has no nexus.toml; Nexus settings were not restored");
    }
    let contents = fs::read_to_string(&staged.file).context("nexus.toml is not valid UTF-8")?;
    if toml::from_str::<toml::Table>(&contents).is_err() {
        // Never put configuration values in the job log as part of a parse error.
        bail!("archive contains invalid nexus.toml");
    }
    Ok(staged)
}

/// Unpacks the entries under `prefix` into `to`. A single file (prefix is the file) lands as
/// `to/<file name>`. Returns how many entries were written.
async fn extract(archive: &Path, prefix: &str, to: &Path) -> anyhow::Result<usize> {
    let archive = archive.to_path_buf();
    let prefix = PathBuf::from(prefix);
    let to = to.to_path_buf();
    tokio::task::spawn_blocking(move || -> anyhow::Result<usize> {
        let mut a = tar::Archive::new(GzDecoder::new(io::BufReader::new(fs::File::open(&archive)?)));
        a.set_preserve_permissions(true);
        a.set_preserve_mtime(true);
        a.set_overwrite(true);
        let mut n = 0;
        for entry in a.entries()? {
            let mut e = entry?;
            let p = e.path()?.into_owned();
            let rel = if p == prefix {
                if e.header().entry_type().is_dir() {
                    fs::create_dir_all(&to)?;
                    continue;
                }
                PathBuf::from(p.file_name().unwrap_or_default())
            } else if let Ok(r) = p.strip_prefix(&prefix) {
                match clean_rel(r) {
                    Some(r) => r,
                    None => continue,
                }
            } else {
                continue;
            };
            if e.header().entry_type() == tar::EntryType::Link {
                // Our own folder copies never hold hard links.
                continue;
            }
            let dst = to.join(&rel);
            through_symlink(&to, &rel)?;
            if let Some(parent) = dst.parent() {
                fs::create_dir_all(parent)?;
            }
            if e.header().entry_type().is_symlink() || !e.header().entry_type().is_dir() {
                // Replace what is there; a symlink in the way must not be followed.
                if fs::symlink_metadata(&dst).is_ok_and(|m| !m.is_dir()) {
                    let _ = fs::remove_file(&dst);
                }
            }
            e.unpack(&dst).with_context(|| format!("writing {}", dst.display()))?;
            n += 1;
        }
        Ok(n)
    })
    .await?
}

/// Fails if a folder on the way from `root` to `root/rel` is a symlink, so a restored link
/// cannot redirect later files elsewhere.
fn through_symlink(root: &Path, rel: &Path) -> anyhow::Result<()> {
    let mut cur = root.to_path_buf();
    let parts: Vec<_> = rel.components().collect();
    for c in parts.iter().take(parts.len().saturating_sub(1)) {
        cur.push(c);
        if fs::symlink_metadata(&cur).is_ok_and(|m| m.file_type().is_symlink()) {
            bail!("{} is a symlink; not writing through it", cur.display());
        }
    }
    Ok(())
}

async fn restore_volume(state: &AppState, archive: &Path, name: &str, target: &str) -> anyhow::Result<()> {
    let d = docker(state)?;
    if d.inspect_volume(target).await.is_err() {
        d.create_volume(VolumeCreateRequest {
            name: Some(target.to_string()),
            ..Default::default()
        })
        .await?;
    }
    // Re-pack the volume's entries with paths relative to the volume root.
    let tmp = scratch(state).join(format!("restore-{target}-{}.tar", now()));
    {
        let archive = archive.to_path_buf();
        let tmp = tmp.clone();
        let prefix = PathBuf::from(format!("volumes/{name}"));
        tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
            let mut a = tar::Archive::new(GzDecoder::new(io::BufReader::new(fs::File::open(&archive)?)));
            let mut out = tar::Builder::new(BufWriter::new(fs::File::create(&tmp)?));
            let mut found = false;
            for entry in a.entries()? {
                let mut e = entry?;
                let p = e.path()?.into_owned();
                let Ok(rel) = p.strip_prefix(&prefix) else { continue };
                let Some(rel) = clean_rel(rel) else { continue };
                found = true;
                if rel.as_os_str().is_empty() {
                    continue;
                }
                let mut h = e.header().clone();
                match h.entry_type() {
                    tar::EntryType::Symlink => {
                        let t = e.link_name()?.unwrap_or_default().into_owned();
                        out.append_link(&mut h, &rel, t)?;
                    }
                    tar::EntryType::Link => {
                        let t = e.link_name()?.unwrap_or_default().into_owned();
                        let Some(t) = t.strip_prefix(&prefix).ok().and_then(clean_rel) else {
                            continue;
                        };
                        out.append_link(&mut h, &rel, t)?;
                    }
                    _ => out.append_data(&mut h, &rel, &mut e)?,
                }
            }
            if !found {
                bail!("the archive holds no volume named {}", prefix.display());
            }
            out.into_inner()?.flush()?;
            Ok(())
        })
        .await??;
    }
    let helper = Helper::new(d, target).await?;
    let res = async {
        let file = tokio::fs::File::open(&tmp).await?;
        let stream = futures_util::stream::unfold(file, |mut f| async move {
            let mut buf = vec![0u8; 256 * 1024];
            match tokio::io::AsyncReadExt::read(&mut f, &mut buf).await {
                Ok(0) | Err(_) => None,
                Ok(n) => {
                    buf.truncate(n);
                    Some((bytes::Bytes::from(buf), f))
                }
            }
        });
        d.upload_to_container(
            &helper.id,
            Some(UploadToContainerOptions {
                path: VOL_MOUNT.into(),
                ..Default::default()
            }),
            bollard::body_stream(stream),
        )
        .await?;
        anyhow::Ok(())
    }
    .await;
    helper.remove().await;
    let _ = tokio::fs::remove_file(&tmp).await;
    res
}

pub fn human_bytes(n: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = n as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 {
        format!("{n} B")
    } else {
        format!("{v:.1} {}", UNITS[u])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_cannot_climb_out() {
        assert_eq!(clean_rel(Path::new("./a/b")), Some(PathBuf::from("a/b")));
        assert_eq!(clean_rel(Path::new("/etc/x")), Some(PathBuf::from("etc/x")));
        assert_eq!(clean_rel(Path::new("a/../../x")), None);
    }

    #[test]
    fn bytes_read_well() {
        assert_eq!(human_bytes(512), "512 B");
        assert_eq!(human_bytes(1536), "1.5 KB");
    }

    #[test]
    fn settings_are_staged_privately_and_invalid_or_missing_config_does_not_replace_live_file() {
        let dir = std::env::temp_dir().join(format!("nexus-config-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&dir).unwrap();
        let target = dir.join("nexus.toml");
        fs::write(&target, "old = true").unwrap();
        let arch = dir.join("settings.tar.gz");

        for (contents, accept) in [(None, false), (Some("secret = ["), false), (Some("new = true"), true)] {
            {
                let mut tar = tar::Builder::new(GzEncoder::new(fs::File::create(&arch).unwrap(), Compression::fast()));
                if let Some(contents) = contents {
                    let mut header = tar::Header::new_gnu();
                    header.set_mode(0o777);
                    header.set_size(contents.len() as u64);
                    header.set_cksum();
                    tar.append_data(&mut header, "nexus/nexus.toml", contents.as_bytes())
                        .unwrap();
                }
                tar.into_inner().unwrap().finish().unwrap();
            }
            let staging = stage_nexus_config(&arch, &target);
            assert_eq!(staging.is_ok(), accept);
            if let Ok(staging) = staging {
                assert_eq!(fs::read_to_string(&staging.file).unwrap(), "new = true");
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    assert_eq!(fs::metadata(&staging.file).unwrap().permissions().mode() & 0o777, 0o600);
                }
            }
            assert_eq!(fs::read_to_string(&target).unwrap(), "old = true");
            assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
        }

        let staging = stage_nexus_config(&arch, &target).unwrap();
        let other_target = dir.join("not-a-file");
        fs::create_dir(&other_target).unwrap();
        let rt = tokio::runtime::Builder::new_current_thread().build().unwrap();
        assert!(rt.block_on(install_nexus_config(&staging, &other_target)).is_err());
        assert_eq!(fs::read_to_string(&target).unwrap(), "old = true");
        rt.block_on(install_nexus_config(&staging, &target)).unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), "new = true");
        drop(staging);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 3);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn tree_round_trip() {
        let base = std::env::temp_dir().join(format!("nexus-bk-{}", now()));
        let src = base.join("src");
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::write(src.join("a.txt"), "hello").unwrap();
        fs::write(src.join("sub/b.txt"), "world").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("a.txt", src.join("link")).unwrap();
        let arch = base.join("x.tar.gz");
        {
            let f = fs::File::create(&arch).unwrap();
            let mut tar: Tar = tar::Builder::new(GzEncoder::new(BufWriter::new(f), Compression::fast()));
            tar.follow_symlinks(false);
            let mut w = Vec::new();
            append_tree(&mut tar, &src, Path::new("paths/srv/app"), &[], &mut w).unwrap();
            assert!(w.is_empty());
            tar.into_inner().unwrap().finish().unwrap().flush().unwrap();
        }
        let rt = tokio::runtime::Builder::new_current_thread().build().unwrap();
        let out = base.join("out");
        let n = rt.block_on(extract(&arch, "paths/srv/app", &out)).unwrap();
        assert!(n >= 3);
        assert_eq!(fs::read_to_string(out.join("sub/b.txt")).unwrap(), "world");
        #[cfg(unix)]
        assert_eq!(fs::read_link(out.join("link")).unwrap(), PathBuf::from("a.txt"));
        fs::remove_dir_all(&base).unwrap();
    }
}
