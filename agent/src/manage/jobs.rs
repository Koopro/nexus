//! Background jobs for Docker work that can outlast an HTTP request: image pulls, compose
//! deploys, container recreation. The panel starts one, gets its id back at once and polls
//! for log lines, so neither the hub proxy's timeout nor a closed tab interrupts the work.

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

use axum::{
    Json,
    extract::{Path, Query, State},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    AppState,
    error::{AppError, AppResult},
};

/// Jobs kept for the panel to look at after they end.
const KEEP_JOBS: usize = 50;
/// Log lines kept per job; older ones are dropped and counted in `dropped`.
const KEEP_LINES: usize = 4000;

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum JobState {
    Running,
    Ok,
    Failed,
}

#[derive(Serialize)]
struct Job {
    id: String,
    kind: String,
    title: String,
    /// What the job works on (stack name, image, container), so pages can find their jobs.
    target: String,
    state: JobState,
    started: u64,
    finished: Option<u64>,
    error: Option<String>,
    /// Anything the job hands back, such as the id of a container it created.
    result: Option<Value>,
    #[serde(skip)]
    lines: VecDeque<String>,
    #[serde(skip)]
    dropped: usize,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[derive(Default)]
pub struct Jobs {
    list: Mutex<VecDeque<Arc<Mutex<Job>>>>,
}

/// Handed to the running job to write its log.
#[derive(Clone)]
pub struct JobLog(Arc<Mutex<Job>>);

impl JobLog {
    pub fn line(&self, line: impl Into<String>) {
        let mut j = self.0.lock().unwrap();
        for l in line.into().lines() {
            if j.lines.len() >= KEEP_LINES {
                j.lines.pop_front();
                j.dropped += 1;
            }
            j.lines.push_back(l.trim_end().to_string());
        }
    }

    /// Keep a safe partial outcome when a job returns an error after some steps succeeded.
    pub fn record_result(&self, value: Value) {
        self.0.lock().unwrap().result = Some(value);
    }

    /// A log no job owns, for running job code outside a job (checks, tests).
    pub fn sink() -> Self {
        Self(Arc::new(Mutex::new(new_job("test", "test", ""))))
    }
}

fn new_job(kind: &str, title: &str, target: &str) -> Job {
    let mut b = [0u8; 8];
    rand::fill(&mut b);
    Job {
        id: hex::encode(b),
        kind: kind.into(),
        title: title.into(),
        target: target.into(),
        state: JobState::Running,
        started: now(),
        finished: None,
        error: None,
        result: None,
        lines: VecDeque::new(),
        dropped: 0,
    }
}

impl Jobs {
    /// Runs `work` in the background and returns the new job's id right away.
    pub fn spawn<F, Fut>(&self, kind: &str, title: impl Into<String>, target: impl Into<String>, work: F) -> String
    where
        F: FnOnce(JobLog) -> Fut + Send + 'static,
        Fut: Future<Output = anyhow::Result<Option<Value>>> + Send + 'static,
    {
        let title = title.into();
        let job = Arc::new(Mutex::new(new_job(kind, &title, &target.into())));
        let id = job.lock().unwrap().id.clone();
        {
            let mut list = self.list.lock().unwrap();
            // Drop the oldest finished jobs; running ones stay however many there are.
            while list.len() >= KEEP_JOBS {
                match list.iter().position(|j| j.lock().unwrap().state != JobState::Running) {
                    Some(i) => {
                        list.remove(i);
                    }
                    None => break,
                }
            }
            list.push_back(job.clone());
        }
        tracing::info!(job = %id, %kind, %title, "job started");
        let log = JobLog(job.clone());
        tokio::spawn(async move {
            // A panic inside the work must still end the job, or the panel waits forever.
            let outcome = tokio::spawn(work(log.clone())).await;
            let mut j = job.lock().unwrap();
            j.finished = Some(now());
            match outcome {
                Ok(Ok(result)) => {
                    j.state = JobState::Ok;
                    j.result = result;
                }
                Ok(Err(e)) => {
                    j.state = JobState::Failed;
                    j.error = Some(format!("{e:#}"));
                }
                Err(e) => {
                    j.state = JobState::Failed;
                    j.error = Some(format!("job crashed: {e}"));
                }
            }
            tracing::info!(job = %j.id, state = ?j.state, "job finished");
        });
        id
    }

    fn get(&self, id: &str) -> Option<Arc<Mutex<Job>>> {
        self.list
            .lock()
            .unwrap()
            .iter()
            .find(|j| j.lock().unwrap().id == id)
            .cloned()
    }

    pub fn running_for(&self, target: &str) -> Option<String> {
        self.list.lock().unwrap().iter().find_map(|j| {
            let j = j.lock().unwrap();
            (j.state == JobState::Running && j.target == target).then(|| j.id.clone())
        })
    }
}

impl std::fmt::Debug for JobState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            JobState::Running => "running",
            JobState::Ok => "ok",
            JobState::Failed => "failed",
        })
    }
}

/// `{ "job": id }`, what every endpoint that starts a job answers.
pub fn started(id: String) -> Json<Value> {
    Json(json!({ "job": id }))
}

pub async fn list(State(state): State<AppState>) -> Json<Value> {
    let jobs: Vec<Value> = state
        .manage
        .jobs
        .list
        .lock()
        .unwrap()
        .iter()
        .rev()
        .map(|j| serde_json::to_value(&*j.lock().unwrap()).unwrap_or_default())
        .collect();
    Json(json!(jobs))
}

#[derive(Deserialize)]
pub struct LinesQuery {
    /// Index of the first line the caller has not seen yet.
    from: Option<usize>,
}

pub async fn get(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<LinesQuery>,
) -> AppResult<Json<Value>> {
    let job = state
        .manage
        .jobs
        .get(&id)
        .ok_or_else(|| AppError::not_found("no such job (finished jobs are kept until Nexus restarts)"))?;
    let j = job.lock().unwrap();
    let from = q.from.unwrap_or(0).max(j.dropped);
    let lines: Vec<&String> = j.lines.iter().skip(from - j.dropped).collect();
    let mut v = serde_json::to_value(&*j).map_err(anyhow::Error::from)?;
    v["lines"] = json!(lines);
    v["next"] = json!(j.dropped + j.lines.len());
    Ok(Json(v))
}
