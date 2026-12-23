//! Scheduled backups of Docker volumes, compose stacks, folders and Nexus's own settings, to a
//! local folder, an SMB/NFS share (e.g. a NAS) or an SFTP server.
//!
//! Plans and their history live on the hub. When a plan is due, the hub asks the machine that
//! holds the data to make the archive and send it to the destination itself (so the data never
//! passes through the hub), follows that machine's job, keeps the history and sends alerts
//! through the monitoring notifiers.

mod age;
pub mod api;
mod dest;
mod drill;
mod engine;
pub mod model;
mod quiesce;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Mutex,
    time::Duration,
};

use anyhow::{anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::RwLock;

use self::model::{Plan, RestoreSpec};
use crate::{
    AppState,
    manage::JobLog,
    monitor::notify::{Alert, Event},
    nodes::LOCAL,
};

/// Runs kept per plan in the history.
const KEEP_HISTORY: usize = 200;

pub struct Backups {
    path: PathBuf,
    history_dir: PathBuf,
    pub config_path: PathBuf,
    pub plans: RwLock<Vec<Plan>>,
    /// Plan id -> hub job id while a run or restore is going.
    pub running: Mutex<HashMap<String, String>>,
    /// Plan id -> when its last run started (unix seconds), for the schedule.
    last_start: Mutex<HashMap<String, i64>>,
}

/// One finished run.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Run {
    pub started: i64,
    pub finished: i64,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "is_legacy_scope")]
    pub freshness_scope: u64,
    /// The agent explicitly reported the saved archive and exact items without warnings.
    /// Absent in older retained history, which cannot prove coverage.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub coverage_evidence: bool,
    /// "schedule" or "manual".
    pub trigger: String,
    #[serde(default)]
    pub file: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub error: String,
    #[serde(default)]
    pub warnings: Vec<String>,
    #[serde(default)]
    pub items: Vec<model::Item>,
}

fn is_legacy_scope(scope: &u64) -> bool {
    *scope == 0
}

fn last_success(history: &[Run], scope: u64) -> Option<i64> {
    history
        .iter()
        .rev()
        .find(|r| r.ok && r.freshness_scope == scope)
        .map(|r| r.finished)
}

/// Positive evidence is deliberately narrower than Backup Watch's last successful timestamp.
/// A later successful run with warnings does not inherit evidence from an older clean run.
fn coverage_run<'a>(history: &'a [Run], scope: u64, items: &[model::Item]) -> Option<&'a Run> {
    history
        .iter()
        .rev()
        .find(|r| r.ok && r.freshness_scope == scope)
        .filter(|r| {
            r.coverage_evidence
                && r.items == items
                && r.items.iter().any(|i| matches!(i, model::Item::Volume { .. }))
                && r.warnings.is_empty()
                && !r.file.is_empty()
                && r.size > 0
                && r.started > 0
                && r.finished >= r.started
        })
}

fn reported_coverage(value: &Value, plan: &Plan) -> bool {
    plan.items.iter().any(|i| matches!(i, model::Item::Volume { .. }))
        && value["file"]
            .as_str()
            .is_some_and(|file| model::archive_time(&plan.prefix, file).is_some())
        && value["size"].as_u64().is_some_and(|size| size > 0)
        && value["warnings"].as_array().is_some_and(Vec::is_empty)
        && serde_json::from_value::<Vec<model::Item>>(value["items"].clone())
            .is_ok_and(|reported| reported == plan.items)
}

pub fn now() -> i64 {
    jiff::Timestamp::now().as_second()
}

impl Backups {
    pub fn load(data_dir: &Path, config_path: &Path) -> anyhow::Result<Self> {
        let path = data_dir.join("backups.json");
        let history_dir = data_dir.join("backups").join("history");
        let plans: Vec<Plan> = match std::fs::read_to_string(&path) {
            Ok(s) => serde_json::from_str(&s)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e.into()),
        };
        let mut last = HashMap::new();
        for p in &plans {
            if let Some(r) = read_history(&history_dir, &p.id).last() {
                last.insert(p.id.clone(), r.started);
            }
        }
        let config_path = std::fs::canonicalize(config_path).unwrap_or_else(|_| config_path.to_path_buf());
        Ok(Self {
            path,
            history_dir,
            config_path,
            plans: RwLock::new(plans),
            running: Mutex::default(),
            last_start: Mutex::new(last),
        })
    }

    pub async fn save(&self, plans: &[Plan]) -> anyhow::Result<()> {
        crate::manage::write_private(&self.path, &serde_json::to_vec_pretty(plans)?).await
    }

    pub fn history(&self, id: &str) -> Vec<Run> {
        read_history(&self.history_dir, id)
    }

    fn record(&self, id: &str, run: &Run) {
        let _ = std::fs::create_dir_all(&self.history_dir);
        let mut all = self.history(id);
        all.push(run.clone());
        let skip = all.len().saturating_sub(KEEP_HISTORY);
        let body: String = all
            .iter()
            .skip(skip)
            .filter_map(|r| serde_json::to_string(r).ok())
            .map(|l| l + "\n")
            .collect();
        let path = self.history_dir.join(format!("{id}.jsonl"));
        let tmp = path.with_extension("tmp");
        if std::fs::write(&tmp, body).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }

    pub fn forget(&self, id: &str) {
        let _ = std::fs::remove_file(self.history_dir.join(format!("{id}.jsonl")));
        self.last_start.lock().unwrap().remove(id);
    }

    /// When the plan runs next on its own.
    pub fn next_run(&self, p: &Plan) -> Option<i64> {
        if p.paused {
            return None;
        }
        let base = self.last_start.lock().unwrap().get(&p.id).copied().unwrap_or(p.updated);
        p.schedule.next_after(base.max(p.updated.min(now())))
    }

    pub fn running_job(&self, id: &str) -> Option<String> {
        self.running.lock().unwrap().get(id).cloned()
    }

    /// Checks every 20 s for due plans. A plan that was due while the hub was off runs once
    /// right after start.
    pub fn start(state: &AppState) {
        let st = state.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(30)).await;
            let mut tick = tokio::time::interval(Duration::from_secs(20));
            loop {
                tick.tick().await;
                let plans = st.backups.plans.read().await.clone();
                let t = now();
                for p in plans {
                    if st.backups.running_job(&p.id).is_some() {
                        continue;
                    }
                    if st.backups.next_run(&p).is_some_and(|n| n <= t) {
                        start_run(&st, &p, "schedule");
                    }
                }
            }
        });
    }
}

fn read_history(dir: &Path, id: &str) -> Vec<Run> {
    std::fs::read_to_string(dir.join(format!("{id}.jsonl")))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

/// Starts a run as a hub job and returns the job id.
pub fn start_run(state: &AppState, plan: &Plan, trigger: &str) -> String {
    let st = state.clone();
    let plan = plan.clone();
    let trigger = trigger.to_string();
    let started = now();
    st.backups.last_start.lock().unwrap().insert(plan.id.clone(), started);
    let target = format!("backup:{}", plan.id);
    let id = state
        .manage
        .jobs
        .spawn("backup", format!("Backup {}", plan.name), target, {
            let st = st.clone();
            let plan = plan.clone();
            move |log| async move {
                let mut res = on_node(&st, &plan.node, "run", plan.spec().wire()?, &log).await;
                if !plan.passphrase.is_empty()
                    && plan.node != LOCAL
                    && res.as_ref().is_err_and(|e| format!("{e:#}").contains("missing field"))
                {
                    res = Err(anyhow!(
                        "update Nexus on this machine first: its version cannot encrypt backups"
                    ));
                }
                finish(&st, &plan, &trigger, started, &res).await;
                res.map(Some)
            }
        });
    state
        .backups
        .running
        .lock()
        .unwrap()
        .insert(plan.id.clone(), id.clone());
    id
}

async fn finish(st: &AppState, plan: &Plan, trigger: &str, started: i64, res: &anyhow::Result<Value>) {
    st.backups.running.lock().unwrap().remove(&plan.id);
    let run = match res {
        Ok(v) => Run {
            started,
            finished: now(),
            ok: true,
            freshness_scope: plan.freshness_scope,
            coverage_evidence: reported_coverage(v, plan),
            trigger: trigger.into(),
            file: v["file"].as_str().unwrap_or_default().into(),
            size: v["size"].as_u64().unwrap_or(0),
            error: String::new(),
            warnings: serde_json::from_value(v["warnings"].clone()).unwrap_or_default(),
            items: plan.items.clone(),
        },
        Err(e) => Run {
            started,
            finished: now(),
            ok: false,
            freshness_scope: plan.freshness_scope,
            coverage_evidence: false,
            trigger: trigger.into(),
            file: String::new(),
            size: 0,
            error: format!("{e:#}"),
            warnings: vec![],
            items: plan.items.clone(),
        },
    };
    st.backups.record(&plan.id, &run);
    if let Ok(v) = res
        && let Some(fp) = v["host_key"].as_str()
    {
        pin_host_key(st, &plan.id, fp).await;
    }
    if !run.ok || plan.notify_success {
        let store = st.monitoring.store.read().await;
        let notifiers: Vec<_> = store
            .notifiers
            .iter()
            .filter(|n| plan.notifiers.contains(&n.id))
            .cloned()
            .collect();
        drop(store);
        if notifiers.is_empty() {
            return;
        }
        let message = if run.ok {
            tr!(
                "Saved {} ({}) in {} s.",
                "{} ({}) in {} s gesichert.",
                run.file,
                engine::human_bytes(run.size),
                run.finished - run.started
            )
        } else {
            run.error.clone()
        };
        st.monitoring.notify(
            st,
            &notifiers,
            Alert {
                event: if run.ok { Event::BackupOk } else { Event::BackupFailed },
                monitor_id: plan.id.clone(),
                monitor: plan.name.clone(),
                kind: "backup",
                target: plan.destination.describe(),
                message,
                time: run.finished,
            },
        );
    }
}

/// Remembers the SFTP host key seen on first contact.
pub async fn pin_host_key(st: &AppState, id: &str, fp: &str) {
    let mut plans = st.backups.plans.write().await;
    let Some(pos) = plans.iter().position(|p| p.id == id) else {
        return;
    };
    let mut next = plans.clone();
    if let model::Destination::Sftp { host_key, .. } = &mut next[pos].destination
        && host_key.is_empty()
    {
        *host_key = fp.to_string();
        if st.backups.save(&next).await.is_ok() {
            *plans = next;
        }
    }
}

/// Starts a restore as a hub job.
pub fn start_restore(state: &AppState, plan: &Plan, node: &str, spec: RestoreSpec) -> String {
    let st = state.clone();
    let node = node.to_string();
    let plan_id = plan.id.clone();
    let id = state.manage.jobs.spawn(
        "restore",
        format!("Restore {}", spec.file),
        format!("backup:{}", plan.id),
        move |log| async move {
            let res = on_node(&st, &node, "restore", serde_json::to_value(&spec)?, &log).await;
            st.backups.running.lock().unwrap().remove(&plan_id);
            res.map(Some)
        },
    );
    state
        .backups
        .running
        .lock()
        .unwrap()
        .insert(plan.id.clone(), id.clone());
    id
}

/// Runs `run` or `restore` on a machine: here directly, elsewhere through its agent API while
/// copying its job log into ours.
async fn on_node(st: &AppState, node: &str, what: &str, body: Value, log: &JobLog) -> anyhow::Result<Value> {
    if node == LOCAL {
        if !st.cfg.features.backup {
            bail!("backups are turned off on this machine (features.backup)");
        }
        return match what {
            "run" => engine::run(st, &model::Spec::from_wire(body).map_err(|e| anyhow!(e))?, log).await,
            _ => engine::restore(st, &serde_json::from_value(body)?, log).await,
        };
    }
    let n = st
        .registry
        .get(node)
        .await
        .ok_or_else(|| anyhow!("machine {node} was removed"))?;
    let started: Value = node_call(
        st,
        &n,
        reqwest::Method::POST,
        &format!("/api/v1/backup/{what}"),
        Some(&body),
    )
    .await?;
    let job = started["job"]
        .as_str()
        .ok_or_else(|| anyhow!("{} did not start a job", n.name))?
        .to_string();
    log.line(format!("Running on {}", n.name));
    let mut from = 0u64;
    let mut misses = 0;
    loop {
        tokio::time::sleep(Duration::from_secs(2)).await;
        let j: Value = match node_call(
            st,
            &n,
            reqwest::Method::GET,
            &format!("/api/v1/jobs/{job}?from={from}"),
            None,
        )
        .await
        {
            Ok(j) => {
                misses = 0;
                j
            }
            Err(e) => {
                misses += 1;
                if misses >= 30 {
                    bail!("lost contact with {}: {e:#}", n.name);
                }
                continue;
            }
        };
        for l in j["lines"].as_array().into_iter().flatten() {
            log.line(l.as_str().unwrap_or_default());
        }
        from = j["next"].as_u64().unwrap_or(from);
        match j["state"].as_str() {
            Some("ok") => return Ok(j["result"].clone()),
            Some("failed") => bail!("{}", j["error"].as_str().unwrap_or("failed")),
            _ => {}
        }
    }
}

/// A JSON call to another machine's agent API.
pub async fn node_call(
    st: &AppState,
    n: &crate::nodes::Node,
    method: reqwest::Method,
    path: &str,
    body: Option<&Value>,
) -> anyhow::Result<Value> {
    let mut req = st
        .http
        .request(method, format!("{}{path}", n.url))
        .bearer_auth(&n.token);
    if let Some(b) = body {
        req = req.json(b);
    }
    let res = req
        .send()
        .await
        .map_err(|_| anyhow!("machine {} is unreachable", n.name))?;
    let status = res.status();
    let v: Value = res.json().await.unwrap_or(json!({}));
    if status == reqwest::StatusCode::NOT_FOUND && v.get("error").is_none() {
        bail!("{} runs an older Nexus without backups; update it first", n.name);
    }
    if !status.is_success() {
        bail!("{}: {}", n.name, v["error"].as_str().unwrap_or(status.as_str()));
    }
    Ok(v)
}

#[cfg(test)]
mod freshness_tests {
    use super::*;

    #[test]
    fn coverage_requires_exact_volume_archive_evidence_and_current_scope() {
        let p: Plan = serde_json::from_value(json!({
            "name": "Media", "prefix": "media-abcd1234", "freshness_scope": 2,
            "destination": { "type": "local", "path": "/tmp" },
            "items": [{ "kind": "volume", "name": "media" }]
        }))
        .unwrap();
        let file = model::archive_name(&p.prefix, 20);
        let mut response = json!({ "file": file, "size": 20, "warnings": [], "items": p.items });
        assert!(reported_coverage(&response, &p));
        response["items"] = json!([{ "kind": "volume", "name": "other" }]);
        assert!(!reported_coverage(&response, &p));
        response["items"] = json!(p.items);
        response["warnings"] = json!(["partial"]);
        assert!(!reported_coverage(&response, &p));
        response["warnings"] = Value::Null;
        assert!(!reported_coverage(&response, &p));

        let mut run: Run = serde_json::from_value(json!({
            "started": 10, "finished": 20, "ok": true, "trigger": "manual",
            "freshness_scope": 2, "file": file, "size": 20, "items": p.items,
            "coverage_evidence": true
        }))
        .unwrap();
        assert!(coverage_run(&[run.clone()], 2, &p.items).is_some());
        assert!(coverage_run(&[run.clone()], 3, &p.items).is_none());
        let mut newer = run.clone();
        newer.finished += 10;
        newer.warnings.push("partial".into());
        assert!(coverage_run(&[run.clone(), newer], 2, &p.items).is_none());
        run.coverage_evidence = false;
        assert!(coverage_run(&[run], 2, &p.items).is_none());
    }

    #[test]
    fn search_retained_successes_for_current_target_only() {
        let run = |t, ok, scope| Run {
            started: t - 1,
            finished: t,
            ok,
            freshness_scope: scope,
            coverage_evidence: false,
            trigger: "manual".into(),
            file: String::new(),
            size: 0,
            error: String::new(),
            warnings: vec![],
            items: vec![],
        };
        let history = [run(10, true, 0), run(20, true, 1), run(30, true, 0), run(40, false, 1)];
        assert_eq!(last_success(&history, 1), Some(20));
        assert_eq!(last_success(&history, 0), Some(30));
        assert_eq!(last_success(&history, 2), None);
        let old: Run = serde_json::from_str(r#"{"started":1,"finished":2,"ok":true,"trigger":"manual"}"#).unwrap();
        assert_eq!(last_success(&[old], 0), Some(2));
    }
}
