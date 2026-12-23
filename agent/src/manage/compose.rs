//! Runs the Docker Compose CLI for stacks. Compose's file format and behaviour are too big to
//! reimplement, so Nexus does what Portainer does and calls `docker compose`.

use std::{path::PathBuf, process::Stdio};

use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    process::Command,
    sync::OnceCell,
};

use super::JobLog;
use crate::AppState;

#[derive(Clone)]
enum Flavor {
    /// The `docker compose` plugin (v2).
    Plugin,
    /// The standalone `docker-compose` binary.
    Standalone,
}

static FLAVOR: OnceCell<Option<(Flavor, String)>> = OnceCell::const_new();

async fn version_of(cmd: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(cmd)
        .args(args)
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .output()
        .await
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

async fn detect() -> Option<(Flavor, String)> {
    FLAVOR
        .get_or_init(|| async {
            if let Some(v) = version_of("docker", &["compose", "version", "--short"]).await {
                return Some((Flavor::Plugin, v));
            }
            version_of("docker-compose", &["version", "--short"])
                .await
                .map(|v| (Flavor::Standalone, v))
        })
        .await
        .clone()
}

/// `{ "version": "2.x" }`, or `null` when no compose is installed.
pub async fn available() -> Value {
    match detect().await {
        Some((_, v)) => json!({ "version": v }),
        None => Value::Null,
    }
}

pub const MISSING: &str = "Docker Compose isn't installed on this machine. Install the docker-compose-plugin package (or Docker's official packages) and try again.";

/// A compose invocation for one project.
pub struct Run {
    pub project: String,
    pub file: PathBuf,
    /// Directory relative paths and `.env` are resolved from. Defaults to the file's folder.
    pub project_dir: Option<PathBuf>,
    pub env_file: Option<PathBuf>,
}

impl Run {
    /// Runs `compose <args>`, streaming its output into the job log. Fails with the last
    /// lines of output when compose exits with an error.
    pub async fn exec(&self, state: &AppState, args: &[&str], log: &JobLog) -> anyhow::Result<()> {
        let (flavor, _) = detect().await.ok_or_else(|| anyhow::anyhow!(MISSING))?;
        let mut cmd = match flavor {
            Flavor::Plugin => {
                let mut c = Command::new("docker");
                c.arg("compose");
                c
            }
            Flavor::Standalone => Command::new("docker-compose"),
        };
        cmd.arg("--project-name").arg(&self.project);
        cmd.arg("--file").arg(&self.file);
        if let Some(d) = &self.project_dir {
            cmd.arg("--project-directory").arg(d);
            cmd.current_dir(d);
        } else if let Some(dir) = self.file.parent().filter(|p| p.is_dir()) {
            cmd.current_dir(dir);
        }
        if let Some(e) = self.env_file.as_ref().filter(|e| e.exists()) {
            cmd.arg("--env-file").arg(e);
        }
        cmd.args(args);
        // Progress bars make no sense in a log; plain output prints one line per step.
        cmd.env("COMPOSE_PROGRESS", "plain")
            .env("COMPOSE_ANSI", "never")
            .env("NO_COLOR", "1");

        // Registry logins stored in Nexus, merged into the user's own docker config.
        let _config_dir = match state.manage.registries.docker_config().await {
            Some(cfg) => {
                let dir = tempdir()?;
                super::write_private(&dir.0.join("config.json"), &serde_json::to_vec(&cfg)?).await?;
                cmd.env("DOCKER_CONFIG", &dir.0);
                Some(dir)
            }
            None => None,
        };

        log.line(format!("$ docker compose -p {} {}", self.project, args.join(" ")));
        let mut child = cmd
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        let out = child.stdout.take().expect("piped");
        let err = child.stderr.take().expect("piped");
        let tail = std::sync::Arc::new(std::sync::Mutex::new(std::collections::VecDeque::<String>::new()));
        let pipe = |r: Box<dyn tokio::io::AsyncRead + Unpin + Send>| {
            let log = log.clone();
            let tail = tail.clone();
            async move {
                let mut lines = BufReader::new(r).lines();
                while let Ok(Some(l)) = lines.next_line().await {
                    log.line(format!("  {l}"));
                    let mut t = tail.lock().unwrap();
                    if t.len() >= 4 {
                        t.pop_front();
                    }
                    t.push_back(l);
                }
            }
        };
        let (_, _, status) = tokio::join!(pipe(Box::new(out)), pipe(Box::new(err)), child.wait());
        let status = status?;
        if !status.success() {
            let tail: Vec<String> = tail.lock().unwrap().iter().cloned().collect();
            anyhow::bail!(
                "docker compose {} failed ({}): {}",
                args.first().copied().unwrap_or(""),
                status
                    .code()
                    .map(|c| format!("exit {c}"))
                    .unwrap_or_else(|| "killed".into()),
                tail.join(" / ")
            );
        }
        Ok(())
    }

    /// Checks a compose file without touching anything. Returns compose's complaint.
    pub async fn validate(&self, state: &AppState) -> Result<(), String> {
        let log = JobLog::sink();
        match tokio::time::timeout(
            std::time::Duration::from_secs(30),
            self.exec(state, &["config", "--quiet"], &log),
        )
        .await
        {
            Ok(Ok(())) => Ok(()),
            Ok(Err(e)) => Err(clean_error(&e.to_string())),
            Err(_) => Err("compose took too long to read the file".into()),
        }
    }
}

/// Turns "docker compose config failed (exit 15): validating …: services.web …" into the part
/// that helps.
fn clean_error(e: &str) -> String {
    match e.split_once("): ") {
        Some((_, rest)) => rest.trim().to_string(),
        None => e.to_string(),
    }
}

/// A private temporary directory, removed on drop.
pub struct TempDir(pub std::path::PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn tempdir() -> anyhow::Result<TempDir> {
    let mut b = [0u8; 8];
    rand::fill(&mut b);
    let p = std::env::temp_dir().join(format!("nexus-docker-{}", hex::encode(b)));
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new().mode(0o700).create(&p)?;
    }
    #[cfg(not(unix))]
    std::fs::create_dir(&p)?;
    Ok(TempDir(p))
}
