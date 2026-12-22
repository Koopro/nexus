//! An opt-in probe for bounded local database archives. This deliberately does not call normal
//! restore, look up production containers, or use the backup destination's writable session.
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{self, BufReader, BufWriter, Read, Write},
    path::{Component, Path, PathBuf},
    time::{Duration, Instant},
};

use anyhow::{anyhow, bail};
use bollard::{
    Docker, body_try_stream,
    errors::Error::DockerResponseServerError,
    models::{
        ContainerCreateBody, HostConfig, HostConfigLogConfig, Mount, MountType, MountVolumeOptions, VolumeCreateRequest,
    },
    query_parameters::{CreateContainerOptions, RemoveContainerOptions, RemoveVolumeOptions, UploadToContainerOptions},
};
use flate2::read::MultiGzDecoder;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::{sync::Semaphore, time::timeout};
use tokio_util::io::ReaderStream;

use super::model::valid_archive_name;
use crate::{AppState, manage::JobLog};

pub const MAX_ARCHIVE: u64 = 256 * 1024 * 1024;
const MAX_PAYLOAD: u64 = 1024 * 1024 * 1024;
const MAX_TAR: u64 = MAX_PAYLOAD + 64 * 1024 * 1024;
const MAX_ENTRIES: usize = 32_000;
pub static SLOT: Semaphore = Semaphore::const_new(1);
const LABEL: &str = "dev.koopro.nexus.restore-drill";
const OWNER: u64 = 999;
const DOCKER_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Engine {
    Postgresql,
    Mongodb,
}

impl Engine {
    fn image(self) -> &'static str {
        match self {
            Self::Postgresql => crate::database_browser::PG_IMAGE,
            Self::Mongodb => crate::database_browser::MONGO_IMAGE,
        }
    }

    fn mount(self) -> &'static str {
        match self {
            Self::Postgresql => "/var/lib/postgresql/data",
            Self::Mongodb => "/data/db",
        }
    }

    fn data(self) -> &'static str {
        match self {
            Self::Postgresql => "pgdata",
            Self::Mongodb => "mongodb",
        }
    }

    fn marker(self) -> &'static str {
        match self {
            Self::Postgresql => "pgdata/PG_VERSION",
            Self::Mongodb => "mongodb/WiredTiger.wt",
        }
    }

    fn script(self) -> &'static str {
        match self {
            Self::Postgresql => include_str!("drill_postgres.sh"),
            Self::Mongodb => include_str!("drill_mongo.sh"),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub file: String,
    pub volume: String,
    pub engine: Engine,
    pub database: String,
    pub collection: String,
}

fn name(s: &str, max: usize, hyphen: bool) -> bool {
    !s.is_empty()
        && s.len() <= max
        && s.as_bytes()[0].is_ascii_alphanumeric()
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || (hyphen && c == b'-'))
}

impl Request {
    pub fn valid(&self) -> bool {
        self.file.len() <= 150
            && valid_archive_name(&self.file)
            && !self.file.ends_with(super::model::ENCRYPTED)
            && name(&self.volume, 128, true)
            && name(&self.database, 32, false)
            && name(&self.collection, 63, false)
            && !matches!(
                self.database.as_str(),
                "admin" | "config" | "local" | "postgres" | "template0" | "template1"
            )
    }
}

struct Workspace(PathBuf);

impl Workspace {
    fn create(root: &Path) -> anyhow::Result<Self> {
        fs::create_dir_all(root)?;
        let dir = root.join(format!("drill-{}", uuid::Uuid::new_v4().simple()));
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(&dir)?;
        Ok(Self(dir))
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

async fn free_space(path: &Path) -> Option<u64> {
    let output = timeout(
        Duration::from_secs(5),
        tokio::process::Command::new("df")
            .args(["-Pk", "--"])
            .arg(path)
            .env("LC_ALL", "C")
            .kill_on_drop(true)
            .output(),
    )
    .await
    .ok()?
    .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = std::str::from_utf8(&output.stdout).ok()?;
    let kib = text.lines().nth(1)?.split_whitespace().nth(3)?.parse::<u64>().ok()?;
    kib.checked_mul(1024)
}

fn clean_path(p: &Path) -> bool {
    !p.as_os_str().is_empty()
        && p.as_os_str().len() <= 1024
        && p.components().all(|c| matches!(c, Component::Normal(_)))
}

/// Repack only the selected preset's relative data into a fresh tar, in one bounded pass.
/// Archive types that can redirect extraction (links, devices, sparse files) aren't imported.
fn repack(source: &Path, out: &Path, req: &Request, expected_size: u64) -> anyhow::Result<()> {
    if !fs::symlink_metadata(source)?.is_file() {
        bail!("not a regular archive");
    }
    let file = fs::File::open(source)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.len() != expected_size || meta.len() > MAX_ARCHIVE {
        bail!("archive was replaced or exceeds the drill limit");
    }
    let mut read = MultiGzDecoder::new(BufReader::new(file).take(expected_size)).take(MAX_TAR + 1);
    let mut archive = tar::Archive::new(&mut read);
    let mut output = tar::Builder::new(BufWriter::new(fs::File::create(out)?));
    let prefix = PathBuf::from("volumes").join(&req.volume);
    let deadline = Instant::now() + Duration::from_secs(90);
    let mut found = HashSet::new();
    let mut payload = 0u64;
    let (mut secret, mut marker) = (false, false);
    for (n, entry) in archive.entries()?.enumerate() {
        if n >= MAX_ENTRIES || Instant::now() >= deadline {
            bail!("archive exceeds drill size or time limits");
        }
        let mut entry = entry?;
        let path = entry.path()?.into_owned();
        if path == prefix {
            if !entry.header().entry_type().is_dir() {
                bail!("invalid volume root");
            }
            continue;
        }
        let Ok(rel) = path.strip_prefix(&prefix) else { continue };
        if !clean_path(rel) || !found.insert(rel.to_path_buf()) {
            bail!("invalid or duplicate volume path");
        }
        let kind = entry.header().entry_type();
        if !kind.is_file() && !kind.is_dir() {
            bail!("unsupported volume entry type");
        }
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(kind);
        header.set_uid(OWNER);
        header.set_gid(OWNER);
        header.set_mode(if kind.is_dir() { 0o700 } else { 0o600 });
        header.set_size(entry.size());
        if rel == Path::new(".nexus-admin-password") {
            if !kind.is_file() || entry.size() != 64 {
                bail!("preset credential missing or invalid");
            }
            let mut password = [0; 64];
            entry.read_exact(&mut password)?;
            if !password.iter().all(u8::is_ascii_hexdigit) {
                bail!("preset credential invalid");
            }
            header.set_mode(0o400);
            output.append_data(&mut header, rel, password.as_slice())?;
            secret = true;
        } else if rel.starts_with(req.engine.data()) {
            if matches!(req.engine, Engine::Postgresql) {
                let tail = rel.strip_prefix("pgdata")?;
                if matches!(
                    tail.to_str(),
                    Some("recovery.signal" | "standby.signal" | "backup_label" | "tablespace_map")
                ) {
                    bail!("restoration of archived recovery or replication directives is not supported");
                }
                if matches!(
                    tail.to_str(),
                    Some(
                        "postgresql.conf"
                            | "postgresql.auto.conf"
                            | "pg_hba.conf"
                            | "pg_ident.conf"
                            | "postmaster.pid"
                            | "postmaster.opts"
                    )
                ) {
                    continue;
                }
            }
            if rel == Path::new(req.engine.marker()) {
                if !kind.is_file() {
                    bail!("invalid database marker");
                }
                marker = true;
            }
            payload = payload
                .checked_add(entry.size())
                .ok_or_else(|| anyhow!("archive too large"))?;
            if payload > MAX_PAYLOAD {
                bail!("expanded database exceeds the drill limit");
            }
            let expected = entry.size();
            let mut counted = (&mut entry).take(expected);
            output.append_data(&mut header, rel, &mut counted)?;
            if counted.limit() != 0 {
                bail!("truncated archive entry");
            }
        }
    }
    // Read through the gzip trailer, so a valid entry prefix with broken CRC does not pass.
    io::copy(&mut read, &mut io::sink())?;
    if read.limit() == 0 || !secret || !marker {
        bail!("archive incomplete or exceeds the drill limit");
    }
    output.into_inner()?.flush()?;
    Ok(())
}

#[derive(Serialize)]
struct ResultState {
    restored: bool,
    verified: bool,
    cleanup: bool,
    status: &'static str,
    resource: Option<String>,
}

fn owned(labels: Option<&HashMap<String, String>>, run: &str) -> bool {
    labels.and_then(|m| m.get(LABEL)).is_some_and(|label| label == run)
}

async fn clean(d: &Docker, name: &str, run: &str) -> bool {
    let container = match timeout(DOCKER_TIMEOUT, d.inspect_container(name, None)).await {
        Ok(Ok(c)) if owned(c.config.as_ref().and_then(|c| c.labels.as_ref()), run) => {
            c.id.filter(|id| id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit()))
        }
        Ok(Err(DockerResponseServerError { status_code: 404, .. })) => None,
        _ => return false,
    };
    if let Some(id) = container
        && !matches!(
            timeout(
                DOCKER_TIMEOUT,
                d.remove_container(
                    &id,
                    Some(RemoveContainerOptions {
                        force: true,
                        v: true,
                        ..Default::default()
                    })
                )
            )
            .await,
            Ok(Ok(())) | Ok(Err(DockerResponseServerError { status_code: 404, .. }))
        )
    {
        return false;
    }
    match timeout(DOCKER_TIMEOUT, d.inspect_volume(name)).await {
        Ok(Ok(volume)) if volume.driver == "local" && owned(Some(&volume.labels), run) => matches!(
            timeout(
                DOCKER_TIMEOUT,
                d.remove_volume(name, Some(RemoveVolumeOptions { force: false }))
            )
            .await,
            Ok(Ok(())) | Ok(Err(DockerResponseServerError { status_code: 404, .. }))
        ),
        Ok(Err(DockerResponseServerError { status_code: 404, .. })) => true,
        _ => false,
    }
}

async fn probe(
    d: &Docker,
    req: &Request,
    name: &str,
    run: &str,
    image: String,
    tar: PathBuf,
    status: &mut ResultState,
) -> anyhow::Result<()> {
    let labels = HashMap::from([(LABEL.to_string(), run.to_string())]);
    let v = d
        .create_volume(VolumeCreateRequest {
            name: Some(name.into()),
            driver: Some("local".into()),
            labels: Some(labels.clone()),
            ..Default::default()
        })
        .await?;
    if v.name != name || v.driver != "local" || !owned(Some(&v.labels), run) || !v.options.is_empty() {
        bail!("volume ownership could not be established");
    }
    let size = tokio::fs::metadata(&tar).await?.len();
    let mountpoint = Path::new(&v.mountpoint);
    if !mountpoint.is_absolute() {
        status.status = "space";
        bail!("Docker volume mountpoint unavailable");
    }
    let inspect_path = if Path::new("/.dockerenv").exists() {
        Path::new("/host").join(mountpoint.strip_prefix("/")?)
    } else {
        mountpoint.to_path_buf()
    };
    if free_space(&inspect_path)
        .await
        .is_none_or(|free| free < size + 256 * 1024 * 1024)
    {
        status.status = "space";
        bail!("Docker volume space unavailable or insufficient");
    }
    let mut tmpfs = HashMap::from([("/tmp".into(), "rw,nosuid,nodev,noexec,size=128m,mode=1777".into())]);
    if matches!(req.engine, Engine::Mongodb) {
        tmpfs.insert(
            "/data/configdb".into(),
            "rw,nosuid,nodev,noexec,size=16m,mode=0700,uid=999,gid=999".into(),
        );
    }
    let container = d
        .create_container(
            Some(CreateContainerOptions {
                name: Some(name.into()),
                ..Default::default()
            }),
            ContainerCreateBody {
                image: Some(image),
                user: Some("999:999".into()),
                entrypoint: Some(vec!["/bin/bash".into(), "-euc".into(), req.engine.script().into()]),
                cmd: Some(vec![]),
                env: Some(vec![
                    format!("NEXUS_DATABASE={}", req.database),
                    format!("NEXUS_COLLECTION={}", req.collection),
                    "HOME=/tmp".into(),
                ]),
                labels: Some(labels),
                healthcheck: Some(bollard::models::HealthConfig {
                    test: Some(vec!["NONE".into()]),
                    ..Default::default()
                }),
                host_config: Some(HostConfig {
                    mounts: Some(vec![Mount {
                        target: Some(req.engine.mount().into()),
                        source: Some(name.into()),
                        typ: Some(MountType::VOLUME),
                        volume_options: Some(MountVolumeOptions {
                            no_copy: Some(true),
                            ..Default::default()
                        }),
                        ..Default::default()
                    }]),
                    network_mode: Some("none".into()),
                    readonly_rootfs: Some(true),
                    cap_drop: Some(vec!["ALL".into()]),
                    security_opt: Some(vec!["no-new-privileges:true".into()]),
                    tmpfs: Some(tmpfs),
                    pids_limit: Some(128),
                    memory: Some(768 * 1024 * 1024),
                    memory_swap: Some(768 * 1024 * 1024),
                    nano_cpus: Some(1_000_000_000),
                    log_config: Some(HostConfigLogConfig {
                        typ: Some("none".into()),
                        ..Default::default()
                    }),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .await?;
    // Inspect the actual mount before writing anything, not just the requested configuration.
    let actual = d.inspect_container(&container.id, None).await?;
    if !owned(actual.config.as_ref().and_then(|c| c.labels.as_ref()), run)
        || actual.host_config.as_ref().and_then(|c| c.network_mode.as_deref()) != Some("none")
        || actual.mounts.as_ref().is_none_or(|mounts| {
            !mounts.iter().any(|m| {
                m.name.as_deref() == Some(name)
                    && m.destination.as_deref() == Some(req.engine.mount())
                    && m.typ.as_deref() == Some("volume")
                    && m.rw == Some(true)
            }) || mounts
                .iter()
                .any(|m| m.name.as_deref().is_some_and(|mounted| mounted != name) || m.typ.as_deref() == Some("bind"))
        })
    {
        bail!("isolated test container could not be confirmed");
    }
    let file = tokio::fs::File::open(tar).await?;
    d.upload_to_container(
        &container.id,
        Some(UploadToContainerOptions {
            path: req.engine.mount().into(),
            no_overwrite_dir_non_dir: Some("true".into()),
            copy_uidgid: Some("false".into()),
        }),
        body_try_stream(ReaderStream::with_capacity(file, 64 * 1024)),
    )
    .await?;
    status.restored = true;
    status.status = "unverified";
    d.start_container(&container.id, None).await?;
    loop {
        let container = d.inspect_container(&container.id, None).await?;
        if let Some(c) = container.state
            && c.status == Some(bollard::models::ContainerStateStatusEnum::EXITED)
        {
            status.verified = c.exit_code == Some(0);
            status.status = if status.verified { "verified" } else { "unverified" };
            return Ok(());
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

pub async fn run(
    state: &AppState,
    req: Request,
    folder: PathBuf,
    expected_size: u64,
    log: &JobLog,
) -> anyhow::Result<Option<serde_json::Value>> {
    let mut result = ResultState {
        restored: false,
        verified: false,
        cleanup: true,
        status: "unavailable",
        resource: None,
    };
    let work = async {
        let d = state.docker.as_ref().ok_or_else(|| anyhow!("Docker unavailable"))?;
        let image = timeout(
            DOCKER_TIMEOUT,
            d.inspect_image(
                req.engine.image(),
                None::<bollard::query_parameters::InspectImageOptions>,
            ),
        )
        .await??
        .id
        .filter(|s| {
            s.strip_prefix("sha256:")
                .is_some_and(|id| id.len() == 64 && id.bytes().all(|c| c.is_ascii_hexdigit()))
        })
        .ok_or_else(|| anyhow!("image unavailable"))?;
        result.status = "space";
        let workspace = Workspace::create(&super::engine::scratch(state))?;
        // Reserve room on this filesystem for the worst-case staged tar before reading.
        if free_space(&workspace.0)
            .await
            .is_none_or(|free| free < MAX_TAR + 256 * 1024 * 1024)
        {
            bail!("scratch space unavailable or insufficient");
        }
        result.status = "archive";
        let tar = workspace.0.join("volume.tar");
        let archive = folder.join(&req.file);
        let (_workspace, req, tar) = tokio::task::spawn_blocking(move || {
            repack(&archive, &tar, &req, expected_size)?;
            Ok::<_, anyhow::Error>((workspace, req, tar))
        })
        .await??;
        let token = uuid::Uuid::new_v4().simple().to_string();
        let name = format!("nexus-drill-{token}");
        result.status = "isolated";
        let outcome = timeout(
            Duration::from_secs(180),
            probe(d, &req, &name, &token, image, tar, &mut result),
        )
        .await;
        let docker_clean = clean(d, &name, &token).await;
        let scratch_clean = fs::remove_dir_all(&_workspace.0).is_ok();
        result.cleanup = docker_clean && scratch_clean;
        if !docker_clean {
            result.resource = Some(name);
        }
        outcome??;
        Ok::<(), anyhow::Error>(())
    }
    .await;
    // Never log a database, user, path, archive content, or Docker diagnostic from this job.
    let data = json!(result);
    log.record_result(data.clone());
    if !result.cleanup {
        bail!("Could not confirm cleanup of isolated restore-drill resources");
    }
    if work.is_err() || !result.verified {
        bail!("Restore drill did not verify a database sample");
    }
    Ok(Some(data))
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Compression, write::GzEncoder};
    use serde_json::json;

    fn request() -> Request {
        serde_json::from_value(json!({
            "file":"demo_2026-12-19_103000.tar.gz",
            "volume":"test_data","engine":"postgresql","database":"app","collection":"notes",
        }))
        .unwrap()
    }

    fn archive(path: &Path, entries: &[(&str, &[u8])]) -> u64 {
        let mut a = tar::Builder::new(GzEncoder::new(fs::File::create(path).unwrap(), Compression::fast()));
        for (path, data) in entries {
            let mut h = tar::Header::new_gnu();
            h.set_size(data.len() as u64);
            h.set_mode(0o777);
            a.append_data(&mut h, path, *data).unwrap();
        }
        let output = a.into_inner().unwrap().finish().unwrap();
        output.metadata().unwrap().len()
    }

    #[test]
    fn restore_drill_body_only_accepts_bounded_names_and_known_fields() {
        let mut req = request();
        assert!(req.valid());
        req.collection = "bad.identifier".into();
        assert!(!req.valid());
        req = request();
        req.database = "postgres".into();
        assert!(!req.valid());
        req = request();
        req.file = "../other.tar.gz".into();
        assert!(!req.valid());
        assert!(
            serde_json::from_value::<Request>(json!({
                "file":"a.tar.gz","volume":"test_data","engine":"postgresql","database":"app","collection":"notes",
                "target":"live_db",
            }))
            .is_err()
        );
    }

    #[test]
    fn stage_only_selected_data_and_refuse_incomplete_archive() {
        let dir = Workspace::create(&std::env::temp_dir()).unwrap();
        let source = dir.0.join("source");
        let target = dir.0.join("target");
        let req = request();
        let secret = [b'a'; 64];
        let files = [
            ("manifest.json", b"fixture".as_slice()),
            ("volumes/other_data/notes.bin", b"other volume"),
            ("volumes/test_data/.nexus-admin-password", &secret),
            ("volumes/test_data/pgdata/PG_VERSION", b"17"),
            (
                "volumes/test_data/pgdata/postgresql.auto.conf",
                b"untrusted fixture config",
            ),
            ("volumes/test_data/pgdata/base/metrics.bin", b"record"),
        ];
        let size = archive(&source, &files);
        assert!(repack(&source, &target, &req, size - 1).is_err());
        assert!(repack(&source, &target, &req, size).is_ok());
        let mut out = tar::Archive::new(fs::File::open(&target).unwrap());
        let entries = out
            .entries()
            .unwrap()
            .map(|e| {
                let e = e.unwrap();
                (
                    e.path().unwrap().into_owned(),
                    e.header().uid().unwrap(),
                    e.header().mode().unwrap(),
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            entries,
            [
                (PathBuf::from(".nexus-admin-password"), OWNER, 0o400),
                (PathBuf::from("pgdata/PG_VERSION"), OWNER, 0o600),
                (PathBuf::from("pgdata/base/metrics.bin"), OWNER, 0o600),
            ]
        );
        let size = archive(&source, &files[..3]);
        assert!(
            repack(&source, &target, &req, size).is_err(),
            "missing database version marker"
        );
        let size = archive(&source, &files);
        fs::OpenOptions::new()
            .write(true)
            .open(&source)
            .unwrap()
            .set_len(size - 5)
            .unwrap();
        assert!(
            repack(&source, &target, &req, size - 5).is_err(),
            "invalid gzip trailer"
        );
        let mut stale = files.to_vec();
        stale.push(("volumes/test_data/pgdata/standby.signal", b""));
        let size = archive(&source, &stale);
        assert!(
            repack(&source, &target, &req, size).is_err(),
            "standby data cannot be probed"
        );
    }

    #[test]
    fn only_a_matching_run_label_is_owned() {
        let labels = HashMap::from([(LABEL.to_string(), "run".to_string())]);
        assert!(owned(Some(&labels), "run"));
        assert!(!owned(Some(&labels), "another"));
        assert!(!owned(None, "run"));
    }
}
