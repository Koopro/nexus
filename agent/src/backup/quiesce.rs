//! A requested Docker shutdown is a precondition, not a best-effort warning.
use std::{
    collections::{BTreeMap, HashMap},
    future::Future,
};

use anyhow::{Context, bail};
use bollard::{
    Docker,
    models::ContainerStateStatusEnum,
    query_parameters::{ListContainersOptions, StartContainerOptions, StopContainerOptions},
};
use tokio::sync::Mutex;

use super::model::Item;
use crate::{
    AppState,
    manage::{JobLog, own_container_id},
};

// Stop windows on this node must not overlap. The caller downloads/uploads outside this lock.
static STOP_WINDOW: Mutex<()> = Mutex::const_new(());

#[derive(Clone, Copy, PartialEq, Eq)]
enum Activity {
    Inactive,
    Running,
    // A paused, restarting, dead, unknown, or otherwise changing process is not quiescent.
    Uncertain,
}

struct User {
    id: String,
    name: String,
    activity: Activity,
}

trait Controller: Sync {
    fn discover(&self, items: &[Item]) -> impl Future<Output = anyhow::Result<Vec<User>>> + Send;
    fn preflight(&self, id: &str) -> impl Future<Output = anyhow::Result<()>> + Send;
    fn stop(&self, id: &str) -> impl Future<Output = anyhow::Result<()>> + Send;
    fn clean_exit(&self, id: &str) -> impl Future<Output = anyhow::Result<bool>> + Send;
    fn start(&self, id: &str) -> impl Future<Output = anyhow::Result<()>> + Send;
}

impl Controller for Docker {
    async fn discover(&self, items: &[Item]) -> anyhow::Result<Vec<User>> {
        let mut users = BTreeMap::new();
        for item in items {
            let filter = match item {
                Item::Volume { name } => ("volume", name.clone()),
                Item::Stack { name } => ("label", format!("com.docker.compose.project={name}")),
                _ => continue,
            };
            let found = self
                .list_containers(Some(ListContainersOptions {
                    all: true,
                    filters: Some(HashMap::from([(filter.0.to_string(), vec![filter.1])])),
                    ..Default::default()
                }))
                .await
                .with_context(|| format!("cannot discover Docker containers using {}", item.label()))?;
            for c in found {
                let id =
                    c.id.filter(|s| !s.is_empty())
                        .context("Docker returned a container without an ID")?;
                let activity = match c.state.map(|s| s.to_string()).as_deref() {
                    Some("created" | "exited" | "stopped") => Activity::Inactive,
                    Some("running") => Activity::Running,
                    _ => Activity::Uncertain,
                };
                let name = c
                    .names
                    .and_then(|n| n.into_iter().next())
                    .map(|s| s.trim_start_matches('/').to_owned())
                    .unwrap_or_else(|| id.chars().take(12).collect());
                users.insert(id.clone(), User { id, name, activity });
            }
        }
        let mut users: Vec<_> = users.into_values().collect();
        users.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(users)
    }

    async fn preflight(&self, id: &str) -> anyhow::Result<()> {
        let c = self.inspect_container(id, None).await?;
        if c.host_config.as_ref().and_then(|cfg| cfg.auto_remove) != Some(false) {
            bail!("the container may be automatically removed on stop");
        }
        if c.config
            .as_ref()
            .and_then(|cfg| cfg.labels.as_ref())
            .is_some_and(|labels| labels.contains_key("com.docker.swarm.service.id"))
        {
            bail!("Docker Swarm manages this container; quiesce the service separately");
        }
        if !c
            .state
            .is_some_and(|s| s.status == Some(ContainerStateStatusEnum::RUNNING))
        {
            bail!("Docker no longer reports a stable running state");
        }
        Ok(())
    }

    async fn stop(&self, id: &str) -> anyhow::Result<()> {
        self.stop_container(
            id,
            Some(StopContainerOptions {
                t: Some(30),
                signal: None,
            }),
        )
        .await?;
        Ok(())
    }

    async fn clean_exit(&self, id: &str) -> anyhow::Result<bool> {
        let s = self
            .inspect_container(id, None)
            .await?
            .state
            .context("missing Docker exit state")?;
        Ok(matches!(
            s.status,
            Some(ContainerStateStatusEnum::EXITED | ContainerStateStatusEnum::STOPPED)
        ) && s.running == Some(false)
            && s.paused != Some(true)
            && s.restarting != Some(true)
            && s.oom_killed != Some(true)
            && s.exit_code == Some(0))
    }

    async fn start(&self, id: &str) -> anyhow::Result<()> {
        self.start_container(id, None::<StartContainerOptions>).await?;
        let running = self
            .inspect_container(id, None)
            .await?
            .state
            .is_some_and(|s| s.status == Some(ContainerStateStatusEnum::RUNNING));
        if !running {
            bail!("Docker did not confirm the container is running");
        }
        Ok(())
    }
}

pub async fn run<T>(
    state: &AppState,
    items: &[Item],
    requested: bool,
    restoring: bool,
    log: &JobLog,
    operation: impl Future<Output = anyhow::Result<T>>,
) -> anyhow::Result<T> {
    if !requested
        || !items
            .iter()
            .any(|i| matches!(i, Item::Volume { .. } | Item::Stack { .. }))
    {
        return operation.await;
    }
    let docker = state
        .docker
        .as_ref()
        .context("Docker is not reachable; container stops cannot be confirmed")?;
    let _window = STOP_WINDOW.lock().await;
    let own = own_container_id();
    let host = std::env::var("HOSTNAME").ok().filter(|s| !s.is_empty());
    let result = guarded(
        docker,
        items,
        own.as_deref().or(host.as_deref()),
        restoring,
        log,
        operation,
    )
    .await;
    state.docker_cache.invalidate_list().await;
    result
}

async fn verify_inactive(docker: &impl Controller, items: &[Item]) -> anyhow::Result<()> {
    for user in docker.discover(items).await? {
        if user.activity != Activity::Inactive {
            bail!("{} is no longer confirmed stopped", user.name);
        }
    }
    Ok(())
}

async fn guarded<T>(
    docker: &impl Controller,
    items: &[Item],
    own: Option<&str>,
    restoring: bool,
    log: &JobLog,
    operation: impl Future<Output = anyhow::Result<T>>,
) -> anyhow::Result<T> {
    let mut stopped = Vec::new();
    let prepared = async {
        let users = docker.discover(items).await?;
        // Reject uncertainty and attempts to stop the Nexus container before touching others.
        for user in &users {
            if user.activity != Activity::Inactive && own.is_some_and(|s| user.id.starts_with(s)) {
                bail!(
                    "{} is running Nexus itself; take a backup without stopping it or move Nexus to another volume",
                    user.name
                );
            }
            if user.activity == Activity::Uncertain {
                bail!(
                    "{} is in an uncertain Docker state; stop it cleanly and try again",
                    user.name
                );
            }
        }
        for user in users.iter().filter(|c| c.activity == Activity::Running) {
            docker
                .preflight(&user.id)
                .await
                .with_context(|| format!("cannot safely stop {}", user.name))?;
        }
        for user in users.into_iter().filter(|c| c.activity == Activity::Running) {
            log.line(format!("Stopping {}", user.name));
            docker
                .stop(&user.id)
                .await
                .with_context(|| format!("could not stop {}; check its state", user.name))?;
            stopped.push(user);
            let user = stopped.last().expect("just pushed");
            if !docker
                .clean_exit(&user.id)
                .await
                .with_context(|| format!("cannot confirm {} stopped", user.name))?
            {
                bail!(
                    "{} did not exit cleanly (Docker must report a normal exit with code 0)",
                    user.name
                );
            }
        }
        verify_inactive(docker, items).await
    }
    .await;

    let ran = prepared.is_ok();
    let result = match prepared {
        Err(err) => {
            Err(err.context("Requested container shutdown was not confirmed; no backup or restore data was written"))
        }
        Ok(()) => {
            let res = operation.await;
            match res {
                Err(err) => Err(err),
                Ok(value) => verify_inactive(docker, items)
                    .await
                    .context(if restoring {
                        "A container changed state during restore; check the restored data before use"
                    } else {
                        "A container changed state during the copy; archive will not be published"
                    })
                    .map(|()| value),
            }
        }
    };
    let mut recovery_failed = Vec::new();
    for user in stopped.iter().rev() {
        match docker.start(&user.id).await {
            Ok(()) => log.line(format!("Started {} again", user.name)),
            Err(err) => {
                log.line(format!("Could not start {} again: {err:#}", user.name));
                recovery_failed.push(user.name.as_str());
            }
        }
    }
    if recovery_failed.is_empty() {
        return result;
    }
    let warning = if restoring && ran {
        "; some or all files may already have been restored"
    } else {
        ""
    };
    let err = anyhow::anyhow!("Could not restart: {}{warning}", recovery_failed.join(", "));
    match result {
        Ok(_) => Err(err),
        Err(original) => Err(anyhow::anyhow!("{original:#}; {err:#}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, sync::Mutex as SyncMutex};

    #[derive(Default)]
    struct Fake {
        active: SyncMutex<BTreeMap<String, Activity>>,
        calls: SyncMutex<Vec<String>>,
        fail_discover: bool,
        blocked: Option<&'static str>,
        fail_stop: Option<&'static str>,
        forced: Option<&'static str>,
        fail_start: Option<&'static str>,
    }

    impl Fake {
        fn running() -> Self {
            Self {
                active: SyncMutex::new(BTreeMap::from([
                    ("db-a".into(), Activity::Running),
                    ("db-b".into(), Activity::Running),
                    ("pre-stopped".into(), Activity::Inactive),
                ])),
                ..Self::default()
            }
        }
        fn note(&self, action: &str, id: &str) {
            self.calls.lock().unwrap().push(format!("{action}:{id}"));
        }
        fn actions(&self) -> Vec<String> {
            self.calls.lock().unwrap().clone()
        }
    }

    impl Controller for Fake {
        async fn discover(&self, _: &[Item]) -> anyhow::Result<Vec<User>> {
            if self.fail_discover {
                bail!("test discovery error");
            }
            Ok(self
                .active
                .lock()
                .unwrap()
                .iter()
                .map(|(id, activity)| User {
                    id: id.clone(),
                    name: id.clone(),
                    activity: *activity,
                })
                .collect())
        }
        async fn preflight(&self, id: &str) -> anyhow::Result<()> {
            if self.blocked == Some(id) {
                bail!("test auto-remove");
            }
            Ok(())
        }
        async fn stop(&self, id: &str) -> anyhow::Result<()> {
            self.note("stop", id);
            if self.fail_stop == Some(id) {
                bail!("test stop error");
            }
            self.active.lock().unwrap().insert(id.into(), Activity::Inactive);
            Ok(())
        }
        async fn clean_exit(&self, id: &str) -> anyhow::Result<bool> {
            Ok(self.forced != Some(id))
        }
        async fn start(&self, id: &str) -> anyhow::Result<()> {
            self.note("start", id);
            if self.fail_start == Some(id) {
                bail!("test start error");
            }
            self.active.lock().unwrap().insert(id.into(), Activity::Running);
            Ok(())
        }
    }

    #[tokio::test]
    async fn discovery_error_does_not_run_copy() {
        let fake = Fake {
            fail_discover: true,
            ..Fake::running()
        };
        let ran = Cell::new(false);
        let err = guarded(&fake, &[], None, false, &JobLog::sink(), async {
            ran.set(true);
            Ok(())
        })
        .await
        .unwrap_err();
        assert!(!ran.get());
        assert!(format!("{err:#}").contains("test discovery error"));
        assert!(fake.actions().is_empty());
    }

    #[tokio::test]
    async fn stop_error_restores_only_previous_running_users_and_never_writes() {
        let fake = Fake {
            fail_stop: Some("db-b"),
            ..Fake::running()
        };
        let ran = Cell::new(false);
        let err = guarded(&fake, &[], None, true, &JobLog::sink(), async {
            ran.set(true);
            Ok(())
        })
        .await
        .unwrap_err();
        assert!(!ran.get());
        assert_eq!(fake.actions(), ["stop:db-a", "stop:db-b", "start:db-a"]);
        assert!(format!("{err:#}").contains("could not stop db-b"));
    }

    #[tokio::test]
    async fn rejects_auto_removed_container_before_stopping_any() {
        let fake = Fake {
            blocked: Some("db-b"),
            ..Fake::running()
        };
        let ran = Cell::new(false);
        let err = guarded(&fake, &[], None, false, &JobLog::sink(), async {
            ran.set(true);
            Ok(())
        })
        .await
        .unwrap_err();
        assert!(!ran.get());
        assert!(format!("{err:#}").contains("test auto-remove"));
        assert!(fake.actions().is_empty());
    }

    #[tokio::test]
    async fn forced_shutdown_is_rejected_and_restarted() {
        let fake = Fake {
            forced: Some("db-a"),
            ..Fake::running()
        };
        let ran = Cell::new(false);
        let err = guarded(&fake, &[], None, false, &JobLog::sink(), async {
            ran.set(true);
            Ok(())
        })
        .await
        .unwrap_err();
        assert!(!ran.get());
        assert!(format!("{err:#}").contains("did not exit cleanly"));
        assert_eq!(fake.actions(), ["stop:db-a", "start:db-a"]);
    }

    #[tokio::test]
    async fn paused_or_own_container_prevents_any_shutdown() {
        let fake = Fake::running();
        fake.active.lock().unwrap().insert("db-b".into(), Activity::Uncertain);
        assert!(
            guarded(&fake, &[], None, false, &JobLog::sink(), async {
                panic!("must not copy");
                #[allow(unreachable_code)]
                Ok(())
            })
            .await
            .is_err()
        );
        assert!(fake.actions().is_empty());
        fake.active.lock().unwrap().insert("db-b".into(), Activity::Running);
        assert!(
            guarded(&fake, &[], Some("db-b"), false, &JobLog::sink(), async {
                panic!("must not copy");
                #[allow(unreachable_code)]
                Ok(())
            })
            .await
            .is_err()
        );
        assert!(fake.actions().is_empty());
    }

    #[tokio::test]
    async fn failed_restart_does_not_skip_other_restarts_or_claim_success() {
        let fake = Fake {
            fail_start: Some("db-b"),
            ..Fake::running()
        };
        let err = guarded(&fake, &[], None, true, &JobLog::sink(), async { Ok(()) })
            .await
            .unwrap_err();
        assert!(format!("{err:#}").contains("files may already have been restored"));
        assert_eq!(fake.actions(), ["stop:db-a", "stop:db-b", "start:db-b", "start:db-a"]);
    }

    #[tokio::test]
    async fn a_new_writer_during_copy_invalidates_the_result() {
        let fake = Fake::running();
        let err = guarded(&fake, &[], None, false, &JobLog::sink(), async {
            fake.active.lock().unwrap().insert("other".into(), Activity::Running);
            Ok(())
        })
        .await
        .unwrap_err();
        assert!(format!("{err:#}").contains("archive will not be published"));
    }
}
