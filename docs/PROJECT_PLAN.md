# NEXUS Project Plan

## Current release: Milestone 2C — backup visibility and notifications

Milestones 1, 2A, and 2B are preserved in commits `89f82b4`, `eb9fdd0`, `e67eb2f8fdb292d0402e28d4d70c346307829958`, and `348f077`. Milestone 2C adds operator-configured backup jobs, authenticated reporting of completed attempts, persistent freshness/failure conditions, and optional ntfy notifications. NEXUS observes backup outcomes only: it does not run, schedule, move, delete, or restore backups.

No backup source, job, credential, ntfy topic, or real notification is preconfigured. Operators create job metadata in the dashboard and integrate an existing backup workflow separately by posting a report with the shared reporting token. Reports require timestamps in UTC, globally unique event IDs, and stable attempt keys; duplicates are idempotent, and delayed attempts do not replace newer state. Overdue detection requires a configured expected interval; no event history means unknown rather than missed.

The Milestone 2A collector remains optional and is not started by Compose. Live Ubuntu installation, production rollout, backup workflow changes, and network/firewall changes require separate explicit approval.

Dependencies are configured documentation; NEXUS does not infer or runtime-verify them. A mapped Docker resource is healthy only when it is freshly observed running with an explicit healthy Docker healthcheck. Missing or unconfigured health information remains unknown; stale or unavailable inventory is never presented as current.

Deferred deliberately: runtime dependency discovery, multi-host resource scoping, network topology/configuration, Minecraft operations, Home Assistant, authentication, public access, and collector deployment to the live Ubuntu host.

No GitHub remote is configured locally. This does not block local implementation or commits. Configure and verify the intended remote before remote CI or pushing; do not overwrite existing Git history.

## Acceptance runbook

1. Do not start or update the checked-in Compose project on a host that already runs NEXUS or other homelab workloads without explicit deployment approval. Use only an isolated test database or a separate host for verification; a full local stack requires reviewed unique project, network, volume, and loopback port names.
2. Apply migrations only to the intended disposable or approved NEXUS database (the API entrypoint also performs this automatically).
3. Observe explicitly configured health-check targets in the dashboard and their persisted history.
4. Use Service topology to add logical services, explicitly map currently observed resources, and configure directed dependency edges.
5. For host metrics, deploy the collector only after explicit approval, use a private authenticated route, and verify the collector's Docker socket access boundary.
6. Configure backup jobs and their expected interval in the private dashboard. Only after review, configure a random `NEXUS_BACKUP_REPORT_TOKEN` in the API environment and a separately secured reporting client. Configure ntfy only when an operator-selected private topic and server are available.

## Decisions

- Local development uses an isolated Compose project and `127.0.0.1:8780` only.
- No Docker socket is mounted in the default stack. The database has no published port.
- Checks execute only configured HTTP(S) URLs with timeout and redirect limits.
- Logical services, observed Docker resources, and configured dependencies are distinct. The optional logical-service endpoint is informational.
- Compose project/service labels give a recreation-stable Docker resource key; other containers use exact IDs and require explicit remapping after recreation.
- No public access, network configuration, runtime dependency discovery, or Minecraft server management is part of Milestone 2B.
- Backup reporting does not execute a backup workflow. The worker evaluates persisted reports and sends notification-outbox events on its existing interval; no notification topic or integration is assumed.
