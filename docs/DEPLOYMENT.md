# Deployment and operations

## Private deployment

From this repository, copy `.env.example` to `.env`, set a random URL-safe `POSTGRES_PASSWORD` and a separate random `NEXUS_ADMIN_PASSWORD` of at least 32 bytes, then run:

```sh
docker compose -p nexus up --build -d
```

This command creates or updates the `nexus` Compose project and may recreate its containers. Do not run it against an existing NEXUS or homelab installation without explicit deployment approval and a verified backup. For isolated evaluation, use a separate host or a reviewed Compose override with unique project, network, volume, and loopback port names; do not share or reconfigure existing resources. The web port is bound to `127.0.0.1:8780`, and PostgreSQL is not published.

The API refuses to start without the administrator password; there is no development-password fallback. Sign in through the local dashboard. Sessions last 12 hours; password rotation invalidates active sessions. Set `NEXUS_COOKIE_SECURE=true` only when the browser reaches NEXUS over HTTPS. The API applies database migrations during its normal container startup.

## Optional infrastructure collector

Host and Docker metrics require the separate `@nexus/collector` process to run on the monitored Ubuntu host. A host process is necessary to read host `/proc`, root filesystem capacity, uptime, network counters, and the local Docker Engine inventory; a containerized collector would report its own namespaces. The collector uses procfs/statfs for host metrics and only Docker container-list/inspect GET endpoints for inventory. Network metrics are cumulative non-loopback interface counters, not rates or guaranteed physical-link totals.

The collector is not started by Compose. It binds to `127.0.0.1:3010` by default and requires a `NEXUS_COLLECTOR_TOKEN`; the worker also requires that token when `NEXUS_COLLECTOR_URL` is set. Keep the token secret. The worker accepts HTTP only for loopback URLs and requires HTTPS for any remote collector; provide trusted certificates. Do not set a collector URL or change the bind address until the private route and firewall policy have been reviewed. Do not expose the collector publicly. Redirects are rejected, and requests have bounded timeouts. Without a configured collector, host/Docker monitoring remains unavailable while service health checks continue normally.

The default Docker socket grants root-equivalent access, even to a collector whose implementation only performs read-only requests. Prefer a host-side socket proxy restricted to `GET /containers/json` and `GET /containers/{id}/json`, granting the collector access only to that proxy socket. If direct socket access is unavoidable, use a dedicated local collector account and treat it as privileged; the service template grants only the configured socket group. Never add the Docker socket to NEXUS web/API containers.

`deploy/nexus-collector.service` is a template, not a ready-to-install unit. Replace its user, group, repository path, package-manager path, environment-file path, and socket-group placeholders using values discovered on the monitored host. Create a dedicated service account, provide an environment file with a unique token, and validate the unit before installation. Installing or starting it on a live Ubuntu host requires separate explicit approval. No host paths, IP addresses, container names, or credentials are assumed by the deployment instructions.

## Repository remote prerequisite

No Git remote is configured in the local repository. Configure and verify the intended GitHub remote before relying on remote CI or pushing these local commits; repository ownership, URL, branch, and access credentials must be supplied by the operator. Do not replace or force-push existing history.

## Logical services and topology

After migrations are applied, open the private dashboard's Service topology section and add operator-defined logical services. Choose a stable lowercase slug, then optionally add descriptive category, tags, environment, and an informational HTTP(S) endpoint. The endpoint is not probed. Select a resource only from currently available Docker inventory; mappings cannot be created when inventory is stale or unavailable.

When a container has the standard Compose project and service labels, NEXUS uses that pair as its resource key so replacement container IDs can remain associated with the same configured logical service. Other containers use their exact container ID; replace the mapping after recreation. Review the displayed key before saving; no container is selected or associated automatically.

Select a logical service and add explicit “this service depends on” relationships. Arrows point from a dependent service to its configured dependency. The database rejects duplicate and self-edges, and the API rejects cycles. The graph documents operator intent; it does not discover or test runtime dependencies. An accessible service list is also provided.

Stale or unavailable Docker inventory is marked and never produces a healthy logical-service status. A running container without a Docker healthcheck remains unknown rather than being declared healthy. This aggregation describes mapped container observations only; it does not include the separate Milestone 1 URL checks or verify application-level behavior.

## Network observability

In the private dashboard's Network observability section, add one explicit target at a time. Choose its descriptive kind, check type, exact hostname/IP, and (for TCP) port; for HTTP(S), provide a credential-free URL for the same host and expected status; for DNS, optionally provide a resolver IP or use the OS resolver. You may add a logical-service association and an operator-defined grouping parent. The parent is a presentation grouping, not proof of physical connectivity or a dependency. The form also configures interval (30 seconds to 24 hours), timeout (250–30000 ms), freshness, and failure/recovery thresholds.

Only individual hostnames/IPs are accepted; CIDR/range scans, discovery, payloads to arbitrary TCP services, shell commands, and device configuration are not supported. The registry is capped at 250 targets. Private RFC1918/ULA addresses are permitted for deliberately configured homelab targets. Loopback, link-local, multicast, unspecified, documentation/benchmark/reserved addresses, recognized IPv4-in-IPv6 translation/tunnel prefixes, common Docker service aliases, and NEXUS/admin ports are blocked. DNS results are checked at probe time and the chosen address is pinned for TCP/HTTP to mitigate rebinding. HTTP uses HEAD and does not follow redirects. DNS probes measure resolution only; TCP measures connect handshake latency only; HTTP measures the HEAD status/latency only.

Repeated failures open one shared incident after the target's failure threshold. Recovery resolves that incident only after the configured consecutive-success threshold and creates an outbox recovery notification. Disable resolves an open incident as `monitoring_disabled`, not as verified recovery. Worker scheduling uses the standard `CHECK_INTERVAL_MS` cycle (60 seconds by default, bounded to 5 seconds–24 hours) and processes at most five target probes concurrently; per-target interval and timeout apply. Stale is based on the configured stale age since the last recorded observation. No first result is unknown. A stale check is not evidence of device failure.

No additional environment variables or credentials are required for generic probes. The adapter interface currently has no registered vendor adapters. ICMP, SNMP, Starlink telemetry, switch-port counters/link speed, AP client/signal metrics, packet loss, and throughput remain unavailable. Reachability to an internet endpoint is only evidence for that single endpoint and does not measure the Starlink connection or guarantee downstream service availability.

The supplied hardware context does not include Starlink or Cudy hardware revision/firmware or the switch hardware revision. TP-Link's official [TL-SG108E support page](https://www.tp-link.com/en/support/download/tl-sg108e/) explicitly requires matching firmware to hardware revision; it does not establish a supported monitoring protocol for the specific installed unit in this environment. Starlink's [support article](https://www.starlink.com/support/article/4b688651-4c6d-3e33-6c29-bb4b064d89e6) did not provide a verifiable local read-only telemetry contract for the Mini in this code review. No documented read-only interface for the installed Cudy AP3600s was verified. NEXUS therefore does not probe undocumented administration pages, assume SNMP availability, or request device credentials. To add vendor metrics later, verify the exact model revision and firmware and provide the official read-only protocol/MIB/API documentation; no live device access is performed by these deployment steps.

## Backup and recovery

Back up with `docker compose -p nexus exec -T db pg_dump -U nexus nexus > nexus.sql`. Restore only to the NEXUS database after stopping the API and worker: `psql -U nexus -d nexus < nexus.sql`. Test restores in an isolated environment before relying on them.

Milestone 2C migrations are additive. They add backup job, attempt, report-event, condition, condition-transition, and notification-outbox tables without rewriting prior incidents, services, mappings, dependencies, or health history. There is no automatic down migration: back up before rollout and use a forward migration to correct mistakes. If reverting application code, leave the additive schema in place; do not drop the new tables without a reviewed restore/rollback procedure.

## Backup visibility and reporting

Create a backup job from the dashboard's Backup visibility section. Give it a stable lowercase slug and name. Optionally associate a logical service and configure its expected interval, grace period, stale threshold, and running timeout. Leave the expected interval blank if there is no reliable schedule; the job will not be marked overdue. Job configuration does not configure or run the underlying backup mechanism.

After reviewing the intended private reporting path, generate a random token of at least 32 bytes and set `NEXUS_BACKUP_REPORT_TOKEN` in the API environment. Store the same value in the existing backup reporter's secret configuration; do not put it in a script committed to source control, command arguments, or logs. Restart/redeploy NEXUS only under an approved deployment process. The reporter can post to the existing web route, for example:

```sh
curl --fail-with-body \
  -H "Content-Type: application/json" \
  -H "X-Nexus-Backup-Token: ${NEXUS_BACKUP_REPORT_TOKEN}" \
  -d '{
    "eventId": "fake-event-0001",
    "attemptKey": "fake-run-2026-01-01",
    "status": "success",
    "startedAt": "2026-01-01T01:00:00Z",
    "completedAt": "2026-01-01T01:02:00Z",
    "eventAt": "2026-01-01T01:02:00Z",
    "durationSeconds": 120,
    "sizeBytes": 1024,
    "summary": "Example report only"
  }' \
  "http://127.0.0.1:8780/api/v1/backup-reports/replace-with-configured-job-slug"
```

The example identifiers and size are fictitious. Use a unique `eventId` for each distinct report event and one stable `attemptKey` for a single backup run (including its running and terminal reports). Allowed statuses are `running`, `success`, and `failure`; timestamps must be UTC ISO-8601. Running reports omit `completedAt`; terminal reports require it. An identical retried event is acknowledged without duplicating history; reusing an event ID with different content conflicts. A running attempt can accept its first terminal result, but a terminal event cannot be overwritten by a delayed competing result. Reports for an older run do not replace newer current status. Include only a short nonsensitive summary: notification text does not include this field, and the API sanitizes common secret/path patterns.

An absent reporting token disables ingestion. No backup workflow is configured by default, and an unreported job remains unknown; it is not proof that a backup did not run. A failed attempt is distinct from overdue freshness. Overdue means the configured expected interval plus grace has passed since the last success, or the latest confirmed terminal attempt if no success has ever been reported. Stale means no accepted report arrived within the configured stale threshold. An optional running timeout applies only when configured. The worker evaluates persisted data on its normal `CHECK_INTERVAL_MS` (default 60 seconds). If NEXUS is down, the reporting client must retry safely with the same event ID; NEXUS does not observe an unreported backup after the fact.

To enable ntfy, configure `NTFY_BASE_URL` (HTTPS recommended), `NTFY_TOPIC`, optional `NTFY_TOKEN`, `NTFY_PRIORITY` (1-5), and `NTFY_TIMEOUT_MS` (500-30000, default 8000) in worker environment configuration. These values are empty/default in `.env.example`; select the server and topic yourself. The topic/token are delivered only to the worker. The dashboard reports configuration readiness and delivery counts without revealing the topic or token. With ntfy unconfigured, report persistence and monitoring continue; queued events are marked unconfigured and can be sent if configuration is later supplied. Transient errors retry with bounded exponential backoff, up to five attempts; there is no repeated reminder policy. Tests use only mocked/in-process notification servers and must never use an actual topic.

The event ledger, attempts, condition transition history, and delivery outcomes have no automatic retention/deletion. Include them in database backups and define a conservative reviewed retention policy before integrating a high-volume reporter. NEXUS does not execute backup jobs, inspect backup file contents, or access/modify backup targets.

## Database backup and restore verification

Use only a local PostgreSQL instance reserved for disposable NEXUS verification. Never set either variable below to a production, homelab, tunnel-forwarded, or otherwise valuable database URL. The PowerShell verifier fails closed unless the source database name starts with `nexus_m3a_test`, the target starts with `nexus_m3a_restore`, both hosts are loopback, and the target contains no user database objects.

1. Create two disposable local databases, `nexus_m3a_test_<unique>` and `nexus_m3a_restore_<unique>`. Apply the current migrations to the source using the normal database migration command and populate it only with test records.
2. Set `NEXUS_RESTORE_SOURCE_URL` and `NEXUS_RESTORE_TARGET_URL` in the current PowerShell process to the respective local database URLs. Use test-only credentials.
3. Run `.\scripts\verify-db-restore.ps1`. It uses `pg_dump` in custom format and `pg_restore`, refuses a non-empty restore target, compares migration history and row counts across services, observations, incidents, infrastructure inventory, topology, backup reporting/outbox, and network monitoring, then removes only its uniquely named temporary dump directory. It leaves the disposable restore database for inspection.
4. Inspect the restore if desired, then drop only the exact disposable databases you created. Do not use the verifier with a real backup or real database.

This procedure verifies database backup/restore mechanics and persisted table coverage, not restoration of the application binary or secrets. Keep the matching source revision and all required settings (`POSTGRES_PASSWORD`, `NEXUS_ADMIN_PASSWORD`, optional backup-report/ntfy/collector settings) in the operator's separate secure secret store. Do not restore an old `.env` into Git or a public location. Rotate administrator and reporting credentials after a suspected exposure; administrator password rotation expires all sessions.

## Recovery checks

- **Database:** preserve the failed state for diagnosis, verify the configured local PostgreSQL endpoint and free storage, restore only from a reviewed NEXUS backup to a disposable database first, and start the matching application revision so migrations run. Do not point NEXUS at an unverified or unrelated volume.
- **API:** inspect `docker compose -p nexus logs api`; `/healthz` is liveness and `/readyz` reports database readiness. After correcting the cause, allow Compose's normal restart policy to recover the API.
- **Worker:** inspect `docker compose -p nexus logs worker`. Health checks, observation persistence, and notification delivery are separate; ntfy outages should leave monitoring active and outbox entries retrying.
- **Notifications:** verify worker-only ntfy configuration and bounded outbox state in the authenticated dashboard. Delivery failures do not require re-running or modifying monitored backup/network jobs.

## Troubleshooting

- `docker compose -p nexus logs api worker` shows structured logs.
- `GET /healthz` checks process liveness; `GET /readyz` checks PostgreSQL.
- A failed check is only an observation. An incident opens after the service threshold and resolves on the next success.
