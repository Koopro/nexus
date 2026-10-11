# NEXUS Project Plan

## Current release: Milestone 3A — security and operational readiness

Milestones 1, 2A, 2B, 2C, and 2D are preserved in commits `89f82b4`, `eb9fdd0`, `e67eb2f8fdb292d0402e28d4d70c346307829958`, `348f077`, `07cc567`, and `e6a2aa069521b82b874642be7970793931133db3`. Milestone 3A adds shared administrator authentication, CSRF protection, URL/error redaction, a durable outbox for service incidents, non-root application runtimes, and a disposable database restore-verification procedure. NEXUS observes backup outcomes only: it does not run, schedule, move, delete, or restore backups. No backup source, job, credential, ntfy topic, or real notification is preconfigured.

Milestone 2D adds explicitly configured single-target DNS, TCP-connectivity, and HTTP(S) HEAD probes, persisted observations, thresholded network incidents, ntfy outbox events, and network target/service association. It does not perform subnet discovery, ICMP, device configuration, packet-loss measurement, or vendor telemetry. Private homelab addresses are supported only as explicitly selected targets and pass the documented reserved-address/management-port policy. No network device inventory is assumed.

The Milestone 2A collector remains optional and is not started by Compose. Live Ubuntu installation, production rollout, backup workflow changes, and network/firewall/device changes require separate explicit approval.

Dependencies are configured documentation; NEXUS does not infer or runtime-verify them. A mapped Docker resource is healthy only when it is freshly observed running with an explicit healthy Docker healthcheck. Missing or unconfigured health information remains unknown; stale or unavailable inventory is never presented as current.

Deferred deliberately: runtime dependency discovery, multi-host resource scoping, network topology/configuration, Minecraft operations, per-user identity/roles, public access, and collector deployment to the live Ubuntu host.

No GitHub remote is configured locally. This does not block local implementation or commits. Configure and verify the intended remote before remote CI or pushing; do not overwrite existing Git history.

## Acceptance runbook

1. Do not start or update the checked-in Compose project on a host that already runs NEXUS or other homelab workloads without explicit deployment approval. Use only an isolated test database or a separate host for verification; a full local stack requires reviewed unique project, network, volume, and loopback port names.
2. Apply migrations only to the intended disposable or approved NEXUS database (the API entrypoint also performs this automatically).
3. Observe explicitly configured health-check targets in the dashboard and their persisted history.
4. Use Service topology to add logical services, explicitly map currently observed resources, and configure directed dependency edges.
5. For host metrics, deploy the collector only after explicit approval, use a private authenticated route, and verify the collector's Docker socket access boundary.
6. Configure backup jobs and network targets only in the private dashboard. Only after review, configure a random `NEXUS_BACKUP_REPORT_TOKEN` in the API environment and a separately secured reporter. Configure ntfy only when an operator-selected private topic and server are available.
7. Before attempting vendor telemetry, provide exact hardware revisions/firmware and verify a documented read-only protocol for each device family. No device-specific telemetry is currently implemented.

## Decisions

- Local development uses an isolated Compose project and `127.0.0.1:8780` only.
- No Docker socket is mounted in the default stack. The database has no published port.
- Existing service checks use configured HTTP(S) endpoints; Milestone 2D network targets use only explicit DNS, TCP-connect, or HTTP(S) HEAD checks.
- Logical services, observed Docker resources, and configured dependencies are distinct. The optional logical-service endpoint is informational.
- Compose project/service labels give a recreation-stable Docker resource key; other containers use exact IDs and require explicit remapping after recreation.
- No public access, network configuration, runtime dependency discovery, or Minecraft server management is part of these monitoring milestones.
- Backup reporting does not execute a backup workflow. The worker evaluates persisted reports and sends notification-outbox events on its existing interval; no notification topic or integration is assumed.
- Local dashboard/API actions require the shared administrator password configured through `NEXUS_ADMIN_PASSWORD`; public access and multi-user authorization remain unsupported.
- Run database backup/restore checks only against local, disposable databases with the `nexus_m3a_test` and `nexus_m3a_restore` name prefixes.
