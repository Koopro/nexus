//! Looks for known security holes in an image with Trivy, in a container that is thrown away
//! afterwards. The scanner is pinned by digest, gets the image through its standard input and
//! has neither the Docker socket nor any capability. Runs only when someone asks.
//!
//! The last result per image is kept in `data_dir/scans.json`.

use std::{
    collections::{BTreeMap, HashMap},
    path::PathBuf,
};

use anyhow::{Context, bail};
use axum::{Json, extract::State};
use bollard::{
    Docker,
    container::LogOutput,
    models::{ContainerCreateBody, HostConfig},
    query_parameters::{
        AttachContainerOptions, CreateContainerOptions, ExportImageOptions, InspectImageOptions, ListImagesOptions,
        RemoveContainerOptions,
    },
};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::{io::AsyncWriteExt, sync::Mutex};

use super::{JobLog, docker, images, jobs, manage};
use crate::{
    AppState,
    error::{AppError, AppResult},
};

/// aquasec/trivy 0.77.0 (multi-arch). By digest, because tags of this image were once
/// replaced with malicious ones (GHSA-69fq-xp46-6x23).
const SCANNER: &str = "aquasec/trivy@sha256:6c905f47039ccead7e05e9c452b9a880e02d5a410d7eb6b70fa71fd9f7f54a36";
/// Keeps the list of known holes, so it isn't downloaded for every image.
const CACHE: &str = "nexus-trivy-cache";
/// Findings kept per image; the counts are always complete.
const TOP: usize = 40;
const MAX_OUTPUT: usize = 16 * 1024 * 1024;
const TARGET: &str = "image-scan";
const NO_OPTIONS: Option<InspectImageOptions> = None;

const SCRIPT: &str = "cat > /tmp/image.tar && exec trivy image --input /tmp/image.tar --no-progress --scanners vuln \
     --timeout 15m --format template --template \
     '{{ range . }}{{ range .Vulnerabilities }}{{ .Severity }}\t{{ .VulnerabilityID }}\t{{ .PkgName }}\t{{ .InstalledVersion }}\t{{ .FixedVersion }}\t{{ .Title }}\n{{ end }}{{ end }}'";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Finding {
    severity: String,
    id: String,
    package: String,
    installed: String,
    fixed: String,
    title: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Scan {
    time: i64,
    /// Severity → number, all of them.
    counts: BTreeMap<String, usize>,
    /// How many of the critical and high ones a newer version fixes.
    fixable: usize,
    top: Vec<Finding>,
    /// The distribution inside gets no more fixes, so an empty list means nothing.
    #[serde(default)]
    outdated: bool,
}

pub struct Scans {
    path: PathBuf,
    write: Mutex<()>,
}

impl Scans {
    pub fn new(data_dir: &std::path::Path) -> Self {
        Self {
            path: data_dir.join("scans.json"),
            write: Mutex::default(),
        }
    }
    async fn read(&self) -> HashMap<String, Scan> {
        tokio::fs::read(&self.path)
            .await
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }
}

fn rank(severity: &str) -> usize {
    ["CRITICAL", "HIGH", "MEDIUM", "LOW"]
        .iter()
        .position(|s| *s == severity)
        .unwrap_or(4)
}

fn parse(text: &str) -> Scan {
    let mut out = Scan::default();
    let mut all: Vec<Finding> = vec![];
    for l in text.lines() {
        let f: Vec<&str> = l.splitn(6, '\t').collect();
        // Titles can hold line breaks; what follows one is not a finding.
        let [severity, id, package, installed, fixed, title] = f[..] else {
            continue;
        };
        if rank(severity) == 4 && severity != "UNKNOWN" {
            continue;
        }
        let cut = |s: &str, n: usize| s.chars().take(n).collect::<String>();
        all.push(Finding {
            severity: severity.to_lowercase(),
            id: cut(id, 40),
            package: cut(package, 80),
            installed: cut(installed, 60),
            fixed: cut(fixed, 80),
            title: cut(title, 200),
        });
    }
    // The same hole in the same package shows up once per file that carries it.
    let key = |f: &Finding| {
        (
            rank(&f.severity.to_uppercase()),
            f.fixed.is_empty(),
            f.id.clone(),
            f.package.clone(),
            f.installed.clone(),
        )
    };
    all.sort_by_key(key);
    all.dedup_by_key(|f| key(f));
    for f in &all {
        *out.counts.entry(f.severity.clone()).or_default() += 1;
        if rank(&f.severity.to_uppercase()) < 2 && !f.fixed.is_empty() {
            out.fixable += 1;
        }
    }
    all.truncate(TOP);
    out.top = all;
    out
}

/// `GET /api/v1/images/scans`: results for the images that are still here.
pub async fn list(State(state): State<AppState>) -> AppResult<Json<Value>> {
    docker(&state)?;
    Ok(Json(json!({
        "scans": state.manage.scans.read().await,
        "job": state.manage.jobs.running_for(TARGET),
        "ready": docker(&state)?.inspect_image(SCANNER, NO_OPTIONS).await.is_ok(),
    })))
}

#[derive(Deserialize)]
pub struct Input {
    id: String,
}

/// `POST /api/v1/images/scan`: starts a job. One at a time, it needs memory and disk space.
pub async fn start(State(state): State<AppState>, Json(input): Json<Input>) -> AppResult<Json<Value>> {
    let d = manage(&state)?.clone();
    if let Some(job) = state.manage.jobs.running_for(TARGET) {
        return Ok(jobs::started(job));
    }
    if !images::valid_reference(&input.id) {
        return Err(AppError::bad_request("not a valid image"));
    }
    let image = d.inspect_image(&input.id, NO_OPTIONS).await?;
    let id = image.id.unwrap_or_default();
    let name = image
        .repo_tags
        .and_then(|t| t.into_iter().next())
        .unwrap_or_else(|| input.id.clone());
    let st = state.clone();
    let title = format!("Security check {name}");
    let job = state.manage.jobs.spawn("scan", title, TARGET, move |log| async move {
        let scan = run(&st, &d, &id, &log).await?;
        if scan.outdated {
            log.line("The system inside this image is too old and gets no more fixes. Holes can go unnoticed.");
        }
        log.line(format!(
            "Found {}",
            if scan.counts.is_empty() {
                "no known security holes".to_owned()
            } else {
                scan.counts
                    .iter()
                    .map(|(s, n)| format!("{n} {s}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            }
        ));
        let scans = &st.manage.scans;
        let _guard = scans.write.lock().await;
        let mut all = scans.read().await;
        let here = d.list_images(Some(ListImagesOptions::default())).await?;
        all.retain(|k, _| here.iter().any(|i| &i.id == k));
        all.insert(id, scan);
        super::write_private(&scans.path, &serde_json::to_vec(&all)?).await?;
        Ok(None)
    });
    Ok(jobs::started(job))
}

async fn run(state: &AppState, d: &Docker, image: &str, log: &JobLog) -> anyhow::Result<Scan> {
    if d.inspect_image(SCANNER, NO_OPTIONS).await.is_err() {
        images::pull_image(state, d, SCANNER, log).await?;
    }
    let body = ContainerCreateBody {
        image: Some(SCANNER.into()),
        entrypoint: Some(vec!["sh".into(), "-c".into()]),
        cmd: Some(vec![SCRIPT.into()]),
        env: Some(vec![
            "TRIVY_DISABLE_TELEMETRY=true".into(),
            "TRIVY_SKIP_VERSION_CHECK=true".into(),
            "TRIVY_CACHE_DIR=/cache".into(),
        ]),
        open_stdin: Some(true),
        stdin_once: Some(true),
        attach_stdin: Some(true),
        attach_stdout: Some(true),
        attach_stderr: Some(true),
        host_config: Some(HostConfig {
            binds: Some(vec![format!("{CACHE}:/cache")]),
            cap_drop: Some(vec!["ALL".into()]),
            security_opt: Some(vec!["no-new-privileges".into()]),
            pids_limit: Some(256),
            memory: Some(2 * 1024 * 1024 * 1024),
            ..Default::default()
        }),
        ..Default::default()
    };
    let id = d.create_container(None::<CreateContainerOptions>, body).await?.id;
    let res = scan_in(d, &id, image, log).await;
    let remove = RemoveContainerOptions {
        force: true,
        v: false,
        ..Default::default()
    };
    if let Err(e) = d.remove_container(&id, Some(remove)).await {
        log.line(format!("The scanner's container could not be removed: {e}"));
    }
    res
}

async fn scan_in(d: &Docker, id: &str, image: &str, log: &JobLog) -> anyhow::Result<Scan> {
    let mut io = d
        .attach_container(
            id,
            Some(AttachContainerOptions {
                stdin: true,
                stdout: true,
                stderr: true,
                stream: true,
                ..Default::default()
            }),
        )
        .await?;
    d.start_container(id, None).await?;
    log.line("Handing the image to the scanner. The first check also downloads the list of known holes.");
    let feed = async {
        let mut tar = d.export_image(image, None::<ExportImageOptions>);
        while let Some(chunk) = tar.next().await {
            io.input.write_all(&chunk?).await.context("the scanner stopped early")?;
        }
        io.input.shutdown().await?;
        anyhow::Ok(())
    };
    let read = async {
        let (mut out, mut err) = (Vec::new(), String::new());
        while let Some(part) = io.output.next().await {
            match part? {
                LogOutput::StdOut { message } => {
                    if out.len() + message.len() > MAX_OUTPUT {
                        bail!("the scanner's answer is too long");
                    }
                    out.extend_from_slice(&message);
                }
                LogOutput::StdErr { message } if err.len() < 16 * 1024 => {
                    err.push_str(&String::from_utf8_lossy(&message));
                }
                _ => {}
            }
        }
        Ok((out, err))
    };
    let (fed, answer) = tokio::join!(feed, read);
    let (out, err) = answer?;
    let code = d.inspect_container(id, None).await?.state.and_then(|s| s.exit_code);
    if code != Some(0) {
        log.line(&*err);
        let last = err
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("no reason given");
        bail!("The check failed: {}", last.chars().take(300).collect::<String>());
    }
    fed?;
    let mut scan = parse(&String::from_utf8_lossy(&out));
    scan.time = crate::monitor::now();
    scan.outdated = err.contains("no longer supported by the distribution");
    Ok(scan)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_scanner_output() {
        let s = parse(
            "LOW\tCVE-1\tzlib\t1.0\t\tminor\n\
             HIGH\tCVE-2\topenssl\t3.0\t3.1\tbad\n\
             CRITICAL\tCVE-3\tcurl\t8.0\t\tno fix yet\nsecond line of a title\n\
             HIGH\tCVE-2\topenssl\t3.0\t3.1\tbad\n\
             CRITICAL\tCVE-4\tcurl\t8.0\t8.1\tfixed\tone\n",
        );
        assert_eq!(
            s.counts,
            BTreeMap::from([("critical".into(), 2), ("high".into(), 1), ("low".into(), 1)])
        );
        assert_eq!(s.fixable, 2);
        // Worst first, and what can be fixed before what can't.
        let ids: Vec<_> = s.top.iter().map(|f| f.id.as_str()).collect();
        assert_eq!(ids, ["CVE-4", "CVE-3", "CVE-2", "CVE-1"]);
        assert_eq!(parse("").counts.len(), 0);
    }
}
