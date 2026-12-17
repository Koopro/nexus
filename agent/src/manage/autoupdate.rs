//! Automatic container updates on a schedule, like Watchtower, on top of the image update check.
//!
//! Each container gets a policy: `off` (never look), `notify` (say when there is a new image) or
//! `auto` (pull it, recreate the container, check that it stays up, and roll back if it doesn't).
//! The policy comes from, in this order: a `nexus.autoupdate` label on the container, a rule for
//! the container, a rule for its compose stack, and the default.
//!
//! Every node runs its own schedule, so updates happen even while the hub is off. What happened
//! is kept in a short history; the hub reads it from every node and sends the notifications.
//!
//! Files: `data_dir/autoupdate.json` (settings and state) and `data_dir/autoupdate-history.json`.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path as FsPath, PathBuf},
    time::Duration,
};

use axum::{
    Json,
    extract::{Query, State},
};
use bollard::{
    Docker,
    query_parameters::{ListContainersOptions, RemoveImageOptions, TagImageOptions},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::Mutex;

use super::{JobLog, containers, docker, images, jobs, manage, stacks};
use crate::{
    AppState,
    error::{AppError, AppResult},
};

/// History entries kept per node.
const KEEP_HISTORY: usize = 300;
/// Label that sets a container's policy, whatever the rules say.
pub const LABEL: &str = "nexus.autoupdate";
/// Watchtower's opt-out label, honoured so moving over keeps excluded containers excluded.
const WATCHTOWER_LABEL: &str = "com.centurylinklabs.watchtower.enable";
/// Job target, so only one run happens at a time and the panel can find it.
const JOB_TARGET: &str = "autoupdate";

fn now() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Policy {
    Off,
    #[default]
    Notify,
    Auto,
}

impl Policy {
    fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "off" | "false" | "no" | "disabled" => Some(Self::Off),
            "notify" | "monitor" | "check" => Some(Self::Notify),
            "auto" | "on" | "true" | "yes" => Some(Self::Auto),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Run on the schedule. Off until someone turns it on.
    pub enabled: bool,
    /// Weekdays to run on, 0 = Monday.
    pub days: Vec<u8>,
    /// Minutes after midnight, in the time zone `utc_offset` minutes east of UTC.
    pub minute: u32,
    pub utc_offset: i32,
    /// For containers no rule or label covers.
    pub default_policy: Policy,
    /// Remove the old image once the new one runs.
    pub cleanup: bool,
    /// How long an updated container must keep running before the update counts as done.
    pub verify_secs: u32,
    /// `container:<name>` or `stack:<name>` → policy.
    pub rules: BTreeMap<String, Policy>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: false,
            days: (0..7).collect(),
            minute: 4 * 60,
            utc_offset: 0,
            default_policy: Policy::Notify,
            cleanup: true,
            verify_secs: 30,
            rules: BTreeMap::new(),
        }
    }
}

impl Settings {
    fn validate(&mut self) -> Result<(), String> {
        self.days.sort_unstable();
        self.days.dedup();
        if self.days.iter().any(|d| *d > 6) {
            return Err("weekdays are 0 (Monday) to 6 (Sunday)".into());
        }
        if self.enabled && self.days.is_empty() {
            return Err("pick at least one weekday".into());
        }
        if self.minute >= 24 * 60 {
            return Err("the time must be within the day".into());
        }
        if self.utc_offset.abs() > 14 * 60 {
            return Err("bad time zone offset".into());
        }
        if !(5..=600).contains(&self.verify_secs) {
            return Err("the check time must be between 5 and 600 seconds".into());
        }
        if self.rules.len() > 2000 {
            return Err("too many rules".into());
        }
        for key in self.rules.keys() {
            let ok = match key.split_once(':') {
                Some(("container", n)) | Some(("stack", n)) => {
                    !n.is_empty() && n.len() <= 255 && !n.chars().any(char::is_control)
                }
                _ => false,
            };
            if !ok {
                return Err(format!("bad rule {key:?}; use container:<name> or stack:<name>"));
            }
        }
        Ok(())
    }

    /// The schedule slot (local minute since 1970) `t` falls in, if it is a run time.
    fn slot_at(&self, t: i64) -> Option<i64> {
        let local = t + i64::from(self.utc_offset) * 60;
        let minute = local.div_euclid(60);
        let day = local.div_euclid(86_400);
        // 1970-01-01 was a Thursday, so Monday = 0 is (day + 3) mod 7.
        let weekday = (day + 3).rem_euclid(7) as u8;
        let in_day = (minute - day * 1440) as u32;
        (self.days.contains(&weekday) && in_day == self.minute).then_some(minute)
    }

    /// Unix time of the next run after `t`.
    fn next_after(&self, t: i64) -> Option<i64> {
        if !self.enabled || self.days.is_empty() {
            return None;
        }
        let off = i64::from(self.utc_offset) * 60;
        let local_day = (t + off).div_euclid(86_400);
        (0..=7).find_map(|i| {
            let day = local_day + i;
            let weekday = (day + 3).rem_euclid(7) as u8;
            let at = day * 86_400 + i64::from(self.minute) * 60 - off;
            (self.days.contains(&weekday) && at > t).then_some(at)
        })
    }
}

/// Settings plus what the scheduler remembers between runs.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Data {
    settings: Settings,
    /// Last schedule slot that ran, so a slot runs once even if the loop wakes twice in it.
    last_slot: i64,
    last_run: Option<i64>,
    /// `{updated, failed, available}` of the last run, or `{error}`.
    last_result: Option<Value>,
    /// image → registry digest whose update was rolled back; it is not tried again.
    held: BTreeMap<String, String>,
    /// image → registry digest already reported, so "update available" is said once.
    reported: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    /// A new image is there for containers set to notify.
    Available,
    /// Containers now run the new image.
    Updated,
    /// The new image didn't work; the containers run the old one again.
    RolledBack,
    /// Something failed and could not be undone, or the pull failed.
    Failed,
    /// Skipped because the same update was rolled back before.
    Held,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    pub seq: u64,
    pub t: i64,
    pub kind: EntryKind,
    pub image: String,
    pub containers: Vec<String>,
    /// Plain-English summary, used for notifications.
    pub message: String,
    /// Short image ids before and after an update.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    /// Why an update was rolled back or failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
struct History {
    seq: u64,
    entries: Vec<Entry>,
}

pub struct AutoUpdate {
    path: PathBuf,
    history_path: PathBuf,
    data: Mutex<Data>,
    history: Mutex<History>,
}

impl AutoUpdate {
    pub fn load(data_dir: &FsPath) -> anyhow::Result<Self> {
        let path = data_dir.join("autoupdate.json");
        let history_path = data_dir.join("autoupdate-history.json");
        Ok(Self {
            data: Mutex::new(read_json(&path)?),
            history: Mutex::new(read_json(&history_path)?),
            path,
            history_path,
        })
    }

    async fn save(&self, data: &Data) -> anyhow::Result<()> {
        super::write_private(&self.path, &serde_json::to_vec_pretty(data)?).await
    }

    async fn record(&self, kind: EntryKind, image: &str, containers: Vec<String>, detail: Detail) {
        let mut h = self.history.lock().await;
        h.seq += 1;
        let entry = Entry {
            seq: h.seq,
            t: now(),
            kind,
            image: image.into(),
            containers,
            message: detail.message,
            from: detail.from,
            to: detail.to,
            reason: detail.reason,
        };
        tracing::info!(image, kind = ?entry.kind, "{}", entry.message);
        h.entries.push(entry);
        let excess = h.entries.len().saturating_sub(KEEP_HISTORY);
        h.entries.drain(..excess);
        if let Ok(body) = serde_json::to_vec(&*h)
            && let Err(e) = super::write_private(&self.history_path, &body).await
        {
            tracing::warn!("could not save the update history: {e}");
        }
    }

    /// Entries after `seq`, and the newest seq.
    pub async fn entries_after(&self, seq: u64) -> (Vec<Entry>, u64) {
        let h = self.history.lock().await;
        let list = h.entries.iter().filter(|e| e.seq > seq).cloned().collect();
        (list, h.seq)
    }
}

fn read_json<T: Default + serde::de::DeserializeOwned>(path: &FsPath) -> anyhow::Result<T> {
    match std::fs::read_to_string(path) {
        Ok(s) => Ok(serde_json::from_str(&s)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(e.into()),
    }
}

/// What an entry says beyond its kind.
#[derive(Default)]
struct Detail {
    message: String,
    from: Option<String>,
    to: Option<String>,
    reason: Option<String>,
}

impl Detail {
    fn text(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            ..Default::default()
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Which containers, which policy

#[derive(Debug, Clone, Serialize)]
pub struct Target {
    pub id: String,
    pub name: String,
    pub image: String,
    #[serde(skip)]
    pub image_id: String,
    pub running: bool,
    pub stack: Option<String>,
    pub service: Option<String>,
    pub policy: Policy,
    /// Where the policy comes from: label, container, stack or default.
    pub source: &'static str,
    /// Nexus runs in this container; it can't replace itself.
    pub own: bool,
}

pub fn policy_for(
    settings: &Settings,
    name: &str,
    stack: Option<&str>,
    labels: &std::collections::HashMap<String, String>,
) -> (Policy, &'static str) {
    if let Some(p) = labels.get(LABEL).and_then(|v| Policy::parse(v)) {
        return (p, "label");
    }
    if labels
        .get(WATCHTOWER_LABEL)
        .is_some_and(|v| v.eq_ignore_ascii_case("false"))
    {
        return (Policy::Off, "label");
    }
    if let Some(p) = settings.rules.get(&format!("container:{name}")) {
        return (*p, "container");
    }
    if let Some(p) = stack.and_then(|s| settings.rules.get(&format!("stack:{s}"))) {
        return (*p, "stack");
    }
    (settings.default_policy, "default")
}

async fn targets(d: &Docker, settings: &Settings) -> anyhow::Result<Vec<Target>> {
    let own = containers::own_container_id();
    let list = d
        .list_containers(Some(ListContainersOptions {
            all: true,
            ..Default::default()
        }))
        .await?;
    let mut out: Vec<Target> = list
        .into_iter()
        .filter_map(|c| {
            let image = c
                .image
                .filter(|i| !i.starts_with("sha256:") && images::valid_reference(i))?;
            let name = c
                .names
                .and_then(|n| n.into_iter().next())
                .map(|n| n.trim_start_matches('/').to_string())
                .unwrap_or_default();
            let labels = c.labels.unwrap_or_default();
            let stack = labels.get("com.docker.compose.project").cloned();
            let service = labels.get("com.docker.compose.service").cloned();
            let (policy, source) = policy_for(settings, &name, stack.as_deref(), &labels);
            let id = c.id.unwrap_or_default();
            Some(Target {
                own: own.as_deref() == Some(id.as_str()),
                id,
                name,
                image: images::with_tag(&image),
                image_id: c.image_id.unwrap_or_default(),
                running: c.state.as_ref().map(|s| s.to_string()) == Some("running".into()),
                stack,
                service,
                policy,
                source,
            })
        })
        .collect();
    out.sort_by(|a, b| a.stack.cmp(&b.stack).then(a.name.cmp(&b.name)));
    Ok(out)
}

// ---------------------------------------------------------------------------------------------
// The run

/// Splits `repo:tag` (the tag is always in the last path part after `with_tag`).
fn repo_and_tag(image: &str) -> Option<(&str, &str)> {
    if image.contains('@') {
        return None;
    }
    image.rsplit_once(':').filter(|(_, tag)| !tag.contains('/'))
}

async fn run(state: &AppState, d: &Docker, log: &JobLog) -> anyhow::Result<Value> {
    let au = &state.manage.autoupdate;
    let settings = au.data.lock().await.settings.clone();
    let all = targets(d, &settings).await?;

    // Image → containers that want to hear about it.
    let mut by_image: BTreeMap<String, Vec<Target>> = BTreeMap::new();
    for t in all.into_iter().filter(|t| t.policy != Policy::Off) {
        by_image.entry(t.image.clone()).or_default().push(t);
    }
    if by_image.is_empty() {
        log.line("No containers to check: every container is set to off.");
        return Ok(json!({ "updated": 0, "failed": 0, "available": 0 }));
    }
    log.line(format!("Checking {} images", by_image.len()));
    let todo = by_image
        .iter()
        .map(|(i, ts)| (i.clone(), ts.iter().map(|t| t.name.clone()).collect()))
        .collect();
    let results = images::check_images(state, d, todo).await;

    let (mut updated, mut failed, mut available) = (0, 0, 0);
    for r in results {
        if let Some(e) = &r.error {
            log.line(format!("  {}: couldn't check ({e})", r.image));
            continue;
        }
        if !r.update {
            log.line(format!("  {}: up to date", r.image));
            continue;
        }
        let ts = by_image.remove(&r.image).unwrap_or_default();
        let (auto, rest): (Vec<Target>, Vec<Target>) = ts
            .into_iter()
            .partition(|t| t.policy == Policy::Auto && t.running && !t.own);
        let held = au.data.lock().await.held.get(&r.image) == Some(&r.digest);

        if auto.is_empty() || held {
            log.line(format!(
                "  {}: update available{}",
                r.image,
                if held {
                    " (held back: this version was rolled back before)"
                } else {
                    ""
                }
            ));
            available += 1;
            let first_time = {
                let mut data = au.data.lock().await;
                let first = data.reported.get(&r.image) != Some(&r.digest);
                data.reported.insert(r.image.clone(), r.digest.clone());
                first
            };
            if first_time {
                let names: Vec<String> = auto.iter().chain(rest.iter()).map(|t| t.name.clone()).collect();
                let (kind, msg) = if held {
                    (
                        EntryKind::Held,
                        "A newer image is available, but it was rolled back before, so it is not installed automatically."
                            .to_string(),
                    )
                } else {
                    (EntryKind::Available, "A newer image is available.".to_string())
                };
                au.record(kind, &r.image, names, Detail::text(msg)).await;
            }
            continue;
        }

        log.line(format!("  {}: updating {}", r.image, names_of(&auto)));
        match update_image(state, d, &r.image, &auto, &settings, log).await {
            Outcome::Updated(msg) => {
                updated += 1;
                {
                    let mut data = au.data.lock().await;
                    data.held.remove(&r.image);
                    data.reported.insert(r.image.clone(), r.digest.clone());
                }
                au.record(EntryKind::Updated, &r.image, names(&auto), msg).await;
                // Containers set to notify on the same image still run the old one.
                if !rest.is_empty() {
                    au.record(
                        EntryKind::Available,
                        &r.image,
                        names(&rest),
                        Detail::text("A newer image is available."),
                    )
                    .await;
                }
            }
            Outcome::RolledBack(msg) => {
                failed += 1;
                {
                    let mut data = au.data.lock().await;
                    data.held.insert(r.image.clone(), r.digest.clone());
                    data.reported.insert(r.image.clone(), r.digest.clone());
                }
                au.record(EntryKind::RolledBack, &r.image, names(&auto), msg).await;
            }
            Outcome::Failed(msg) => {
                failed += 1;
                au.record(EntryKind::Failed, &r.image, names(&auto), msg).await;
            }
        }
    }
    if updated + failed + available == 0 {
        log.line("Everything is up to date.");
    }
    Ok(json!({ "updated": updated, "failed": failed, "available": available }))
}

fn names(ts: &[Target]) -> Vec<String> {
    ts.iter().map(|t| t.name.clone()).collect()
}

fn names_of(ts: &[Target]) -> String {
    names(ts).join(", ")
}

enum Outcome {
    Updated(Detail),
    RolledBack(Detail),
    Failed(Detail),
}

fn problem(message: String, reason: String) -> Detail {
    Detail {
        message,
        reason: Some(reason),
        ..Default::default()
    }
}

/// Pulls the image, moves the containers over, waits to see them stay up, and on any trouble
/// points the tag back at the old image and moves them back.
async fn update_image(
    state: &AppState,
    d: &Docker,
    image: &str,
    targets: &[Target],
    settings: &Settings,
    log: &JobLog,
) -> Outcome {
    let Some((repo, tag)) = repo_and_tag(image) else {
        let why = "Images pinned to a digest can't be updated automatically.".to_string();
        return Outcome::Failed(problem(why.clone(), why));
    };
    let old_ids: BTreeSet<String> = targets
        .iter()
        .map(|t| t.image_id.clone())
        .filter(|i| !i.is_empty())
        .collect();
    // Keep the old image under a second tag. With Docker's containerd image store an image whose
    // tag moves to a newer pull is gone at once, and there would be nothing to roll back to.
    let backup_tag = backup_tag_for(tag);
    let backup = format!("{repo}:{backup_tag}");
    let old = (old_ids.len() == 1).then(|| old_ids.iter().next().cloned()).flatten();
    let have_backup = match &old {
        Some(old) => d
            .tag_image(
                old,
                Some(TagImageOptions {
                    repo: Some(repo.to_string()),
                    tag: Some(backup_tag.clone()),
                }),
            )
            .await
            .map_err(|e| log.line(format!("Could not keep the old image: {}", AppError::from(e).1)))
            .is_ok(),
        None => false,
    };

    if let Err(e) = images::pull_image(state, d, image, log).await {
        log.line(format!("Pull failed: {e:#}"));
        if have_backup {
            let _ = d.remove_image(&backup, None::<RemoveImageOptions>, None).await;
        }
        return Outcome::Failed(problem(
            format!("The new image could not be downloaded: {e:#}"),
            format!("{e:#}"),
        ));
    }
    let new_id = d
        .inspect_image(image, None::<bollard::query_parameters::InspectImageOptions>)
        .await
        .ok()
        .and_then(|i| i.id)
        .unwrap_or_default();

    let moved = move_over(state, d, targets, log).await;
    let trouble = match moved {
        Err(e) => Some(format!("{e:#}")),
        Ok(()) => verify(d, targets, settings.verify_secs, log).await.err(),
    };
    let Some(why) = trouble else {
        if settings.cleanup {
            if have_backup {
                let _ = d.remove_image(&backup, None::<RemoveImageOptions>, None).await;
            }
            for old in old_ids.iter().filter(|o| **o != new_id) {
                match d.remove_image(old, None::<RemoveImageOptions>, None).await {
                    Ok(_) => log.line(format!("Removed the old image {}", short(old))),
                    // Already gone with the tag, or still used by another container.
                    Err(e) => tracing::debug!("old image {old} kept: {e}"),
                }
            }
        } else if have_backup {
            log.line(format!("Kept the old image as {backup}"));
        }
        state.docker_cache.invalidate_list().await;
        let from = old_ids.iter().map(|i| short(i)).collect::<Vec<_>>().join(", ");
        return Outcome::Updated(Detail {
            message: if from.is_empty() {
                format!("Updated to {}.", short(&new_id))
            } else {
                format!("Updated from {from} to {}.", short(&new_id))
            },
            from: (!from.is_empty()).then_some(from),
            to: Some(short(&new_id)),
            reason: None,
        });
    };

    log.line(format!("The update didn't work: {why}"));
    let Some(old) = old.filter(|_| have_backup) else {
        return Outcome::Failed(problem(
            format!("{why}. The containers ran different old images, so they could not be rolled back."),
            why,
        ));
    };
    log.line(format!("Rolling back to {}", short(&old)));
    let back = async {
        d.tag_image(
            &backup,
            Some(TagImageOptions {
                repo: Some(repo.to_string()),
                tag: Some(tag.to_string()),
            }),
        )
        .await
        .map_err(|e| anyhow::anyhow!(AppError::from(e).1))?;
        move_over(state, d, targets, log).await
    }
    .await;
    state.docker_cache.invalidate_list().await;
    match back {
        Ok(()) => {
            let _ = d.remove_image(&backup, None::<RemoveImageOptions>, None).await;
            // The new image is left without a tag; remove it so broken versions don't pile up.
            if settings.cleanup && !new_id.is_empty() && new_id != old {
                let _ = d.remove_image(&new_id, None::<RemoveImageOptions>, None).await;
            }
            log.line("Rolled back; the old image runs again");
            Outcome::RolledBack(problem(
                format!("{why}. Rolled back to the previous image; this version will not be installed automatically."),
                why,
            ))
        }
        Err(e) => {
            log.line(format!("Rolling back failed too: {e:#}"));
            Outcome::Failed(problem(
                format!("{why}. Rolling back failed too: {e:#}. The old image is still there as {backup}."),
                format!("{why}; rolling back failed too: {e:#}"),
            ))
        }
    }
}

/// `<tag>-nexus-prev`, cut so it stays within Docker's 128 characters.
fn backup_tag_for(tag: &str) -> String {
    let keep: String = tag.chars().take(128 - 11).collect();
    format!("{keep}-nexus-prev")
}

fn short(id: &str) -> String {
    id.trim_start_matches("sha256:").chars().take(12).collect()
}

/// Recreates the containers on whatever the image tag now points at: compose services through
/// their stack, standalone containers one by one.
async fn move_over(state: &AppState, d: &Docker, targets: &[Target], log: &JobLog) -> anyhow::Result<()> {
    let mut by_stack: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for t in targets {
        match (&t.stack, &t.service) {
            (Some(stack), Some(service)) => {
                anyhow::ensure!(
                    !service.starts_with('-') && !service.is_empty(),
                    "odd service name {service:?}"
                );
                by_stack.entry(stack).or_default().push(service.clone());
            }
            _ => {
                containers::recreate_with(state, d, &t.name, None, false, log).await?;
            }
        }
    }
    for (stack, mut services) in by_stack {
        services.sort();
        services.dedup();
        log.line(format!("Recreating {} in stack {stack}", services.join(", ")));
        stacks::redeploy_for_update(state, stack, &services, log).await?;
    }
    state.docker_cache.invalidate_list().await;
    Ok(())
}

/// Watches the containers for `secs`: each must keep running without restarting, and one with
/// a health check must end up healthy (waiting up to two more minutes while it is starting).
async fn verify(d: &Docker, targets: &[Target], secs: u32, log: &JobLog) -> Result<(), String> {
    log.line(format!("Checking that {} stay up for {secs} s", names_of(targets)));
    let started = tokio::time::Instant::now();
    let window = Duration::from_secs(u64::from(secs));
    let mut restarts: BTreeMap<String, i64> = BTreeMap::new();
    loop {
        let mut starting = false;
        for t in targets {
            let info = d
                .inspect_container(&t.name, None)
                .await
                .map_err(|e| format!("{}: {}", t.name, AppError::from(e).1))?;
            let st = info.state.unwrap_or_default();
            let count = info.restart_count.unwrap_or(0);
            let first = *restarts.entry(t.name.clone()).or_insert(count);
            if st.restarting == Some(true) || count > first {
                return Err(format!("{} keeps restarting", t.name));
            }
            if st.running != Some(true) {
                let code = st.exit_code.unwrap_or(0);
                return Err(format!("{} stopped (exit code {code})", t.name));
            }
            match st.health.and_then(|h| h.status).map(|s| s.to_string()).as_deref() {
                Some("unhealthy") => return Err(format!("{} is unhealthy", t.name)),
                Some("starting") => starting = true,
                _ => {}
            }
        }
        let elapsed = started.elapsed();
        if elapsed >= window && !starting {
            log.line("All containers are up");
            return Ok(());
        }
        if elapsed >= window + Duration::from_secs(120) {
            return Err("the health check did not pass within two minutes".into());
        }
        tokio::time::sleep(Duration::from_secs(3)).await;
    }
}

/// Starts a run as a job, unless one is running already.
fn start_run(state: &AppState, d: Docker, scheduled: bool) -> String {
    if let Some(id) = state.manage.jobs.running_for(JOB_TARGET) {
        return id;
    }
    let st = state.clone();
    state.manage.jobs.spawn(
        "autoupdate",
        if scheduled {
            "Scheduled container updates"
        } else {
            "Container updates"
        },
        JOB_TARGET,
        move |log| async move {
            let res = run(&st, &d, &log).await;
            let summary = match &res {
                Ok(v) => v.clone(),
                Err(e) => json!({ "error": format!("{e:#}") }),
            };
            {
                let au = &st.manage.autoupdate;
                let mut data = au.data.lock().await;
                data.last_run = Some(now());
                data.last_result = Some(summary);
                if let Err(e) = au.save(&data).await {
                    tracing::warn!("could not save auto-update state: {e}");
                }
            }
            res.map(Some)
        },
    )
}

/// Wakes every 20 seconds and starts a run when the schedule says so.
pub fn start(state: &AppState) {
    let Some(d) = state.docker.clone() else { return };
    if !state.cfg.features.docker_manage {
        return;
    }
    let st = state.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(20)).await;
            let due = {
                let au = &st.manage.autoupdate;
                let mut data = au.data.lock().await;
                match data.settings.enabled.then(|| data.settings.slot_at(now())).flatten() {
                    Some(slot) if slot != data.last_slot => {
                        data.last_slot = slot;
                        let _ = au.save(&data).await;
                        true
                    }
                    _ => false,
                }
            };
            if due {
                tracing::info!("starting scheduled container updates");
                start_run(&st, d.clone(), true);
            }
        }
    });
}

// ---------------------------------------------------------------------------------------------
// API

/// Settings, state and every container with the policy it ends up with.
pub async fn get(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let d = docker(&state)?;
    let data = state.manage.autoupdate.data.lock().await;
    let settings = data.settings.clone();
    let (last_run, last_result) = (data.last_run, data.last_result.clone());
    let held: Vec<String> = data.held.keys().cloned().collect();
    drop(data);
    let list = targets(d, &settings).await?;
    Ok(Json(json!({
        "settings": settings,
        "next_run": settings.next_after(now()),
        "last_run": last_run,
        "last_result": last_result,
        "held": held,
        "job": state.manage.jobs.running_for(JOB_TARGET),
        "containers": list,
        "can_manage": state.cfg.features.docker_manage,
    })))
}

pub async fn put(State(state): State<AppState>, Json(mut input): Json<Settings>) -> AppResult<Json<Value>> {
    manage(&state)?;
    input.validate().map_err(AppError::bad_request)?;
    let au = &state.manage.autoupdate;
    let mut data = au.data.lock().await;
    // A changed schedule may fall on the current minute; don't let the old slot block it.
    data.settings = input;
    au.save(&data).await?;
    Ok(Json(json!({ "ok": true, "next_run": data.settings.next_after(now()) })))
}

/// Runs now, whatever the schedule says.
pub async fn run_now(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let d = manage(&state)?.clone();
    Ok(jobs::started(start_run(&state, d, false)))
}

#[derive(Deserialize)]
pub struct HistoryQuery {
    #[serde(default)]
    after: u64,
}

pub async fn history(State(state): State<AppState>, Query(q): Query<HistoryQuery>) -> Json<Value> {
    let (mut entries, latest) = state.manage.autoupdate.entries_after(q.after).await;
    entries.reverse();
    Json(json!({ "entries": entries, "latest": latest }))
}

/// Lets an update that was rolled back be tried again on the next run.
#[derive(Deserialize)]
pub struct ReleaseInput {
    image: String,
}

pub async fn release(State(state): State<AppState>, Json(input): Json<ReleaseInput>) -> AppResult<Json<Value>> {
    manage(&state)?;
    let au = &state.manage.autoupdate;
    let mut data = au.data.lock().await;
    data.held.remove(&input.image);
    data.reported.remove(&input.image);
    au.save(&data).await?;
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn policy_order() {
        let mut s = Settings::default();
        s.rules.insert("stack:media".into(), Policy::Auto);
        s.rules.insert("container:media-db".into(), Policy::Off);
        let none = HashMap::new();
        assert_eq!(policy_for(&s, "x", None, &none), (Policy::Notify, "default"));
        assert_eq!(
            policy_for(&s, "media-app", Some("media"), &none),
            (Policy::Auto, "stack")
        );
        assert_eq!(
            policy_for(&s, "media-db", Some("media"), &none),
            (Policy::Off, "container")
        );
        let mut labels = HashMap::new();
        labels.insert(LABEL.to_string(), "auto".to_string());
        assert_eq!(
            policy_for(&s, "media-db", Some("media"), &labels),
            (Policy::Auto, "label")
        );
        let mut wt = HashMap::new();
        wt.insert(WATCHTOWER_LABEL.to_string(), "false".to_string());
        assert_eq!(policy_for(&s, "a", Some("media"), &wt), (Policy::Off, "label"));
    }

    #[test]
    fn schedule_slots() {
        let s = Settings {
            enabled: true,
            days: vec![0], // Monday
            minute: 4 * 60,
            utc_offset: 60,
            ..Default::default()
        };
        // Monday 2026-12-14 03:00 UTC = 04:00 at UTC+1.
        let monday_4 = 1_797_217_200;
        assert!(s.slot_at(monday_4).is_some());
        assert!(s.slot_at(monday_4 + 30).is_some());
        assert_eq!(s.slot_at(monday_4), s.slot_at(monday_4 + 59));
        assert!(s.slot_at(monday_4 + 60).is_none());
        assert!(s.slot_at(monday_4 + 86_400).is_none());
        assert_eq!(s.next_after(monday_4 - 10), Some(monday_4));
        assert_eq!(s.next_after(monday_4), Some(monday_4 + 7 * 86_400));
    }

    #[test]
    fn splits_tags() {
        assert_eq!(repo_and_tag("nginx:latest"), Some(("nginx", "latest")));
        assert_eq!(
            repo_and_tag("localhost:5000/app:1.2"),
            Some(("localhost:5000/app", "1.2"))
        );
        assert_eq!(repo_and_tag("a/b@sha256:abc"), None);
    }

    #[test]
    fn validates_rules() {
        let mut s = Settings::default();
        s.rules.insert("container:web".into(), Policy::Auto);
        assert!(s.validate().is_ok());
        s.rules.insert("bogus".into(), Policy::Auto);
        assert!(s.validate().is_err());
    }
}
