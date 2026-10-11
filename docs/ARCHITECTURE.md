# Architecture

NEXUS is a pnpm modular monolith. `apps/web` is a Next.js dashboard and contains no database access. `apps/api` owns REST routes, validation, audit records, and service/incident queries. `apps/worker` executes scheduled health checks. Shared request types live in `packages/contracts`; schema, migration and data operations live in `packages/database`; external notification code lives in `packages/integrations`.

```
Browser -> web (Next.js) -> api (/api/v1) -> PostgreSQL
                                      ^          ^
                                      |          |
                             worker -- health observations
```

## Read-only infrastructure monitoring

Milestone 2A adds an optional `apps/collector` process intended to run directly on a monitored Ubuntu host. It reads host `/proc` and root-filesystem capacity data and Docker's local API, then exposes an authenticated, read-only snapshot endpoint. The worker polls it using bounded requests and persists host samples plus the latest successful container inventory. The API serves persisted data; neither the dashboard nor public API contacts Docker or mounts its socket. A failed Docker poll is recorded separately from host availability, and old container rows are not presented as current.

Docker Compose does not start or mount this collector by default. A host agent is necessary for accurate host disk, uptime, network, and Docker metrics: a containerized collector would otherwise observe its own namespaces rather than the Ubuntu host. Host CPU, memory, uptime, root filesystem capacity, and cumulative non-loopback network counters are read from Linux procfs/statfs. Network totals aggregate interface counters and may double-count traffic traversing bridges or virtual interfaces. The collector has no lifecycle, shell, or arbitrary Docker API endpoints; its Docker client permits only container-list and container-inspect GET paths.

The collector defaults to loopback binding and requires a bearer token for snapshots. The worker uses HTTP only for loopback collectors and HTTPS for remote routes. It must only be given a reviewed private route when the worker runs on another host. The default Docker Engine socket grants broad daemon privileges to any process with access, regardless of the collector's read-only code paths; deployment uses a dedicated host account and must document the chosen socket access. A narrowly allow-listed host socket proxy is preferable where available. This collector is not deployed by Compose.

The worker selects due checks, makes bounded outbound requests, then locks the corresponding service row while persisting each result transactionally. A partial unique index permits only one open incident per service, preventing duplicated alerts during prolonged outages. Recovery resolves that same incident.

## Service registry and topology

Milestone 2B adds `logical_services`, separate from the existing `services` table of configured HTTP probe targets. Logical services are operator-defined records with a stable slug and descriptive metadata; their optional endpoint is informational and is not probed. Resource mappings connect a logical service to an explicitly selected Docker resource key. Dependencies are explicit directed edges: service A depends on service B. No relationship is inferred from names, hosts, networks, ports, or co-occurrence.

The collector uses the allow-listed Docker Compose project and service labels, when both are present, to form a recreation-stable resource key. Other containers use their exact container ID; operators must rebind those mappings after container recreation. Only the configured resource key, ordinary container inventory fields, and last observed state are used; arbitrary Docker labels and environment variables are not collected. Resource mappings persist independently from the changing observed inventory.

The topology API returns configured logical services, mappings, dependency edges, and current inventory status. Service status is an explicitly limited aggregation of mapped container observations: all mapped resources must be freshly observed and report a running, healthy healthcheck to display healthy. Missing healthchecks or missing mappings remain unknown; failed containers are unhealthy; paused or restarting containers are degraded. Stale or unavailable collector data never displays an old resource sample as current. Logical-service endpoint URLs and Milestone 1 HTTP probe results are not implicitly combined with this aggregation.

Dependency edges are serialized for cycle checks with a PostgreSQL transaction advisory lock and protected by foreign keys, a self-edge check, and a unique source/target index. Deleting a logical service cascades only its configured mappings and dependency edges; legacy checks, incidents, and health history remain separate.

The resource key currently has no host component because Milestone 2A has one configured collector and no host registry. Do not treat keys as globally unique across multiple collectors; multi-host collection needs an explicitly scoped host identity before it is supported.

## Backup reporting and notification delivery

Milestone 2C adds `backup_jobs`, `backup_attempts`, `backup_report_events`, `backup_conditions`, `backup_condition_events`, and `backup_notification_outbox`. A backup job is an operator-configured report source, optionally linked to a logical service. NEXUS never executes or schedules backups. The reporting client posts a bounded event to `POST /api/v1/backup-reports/:slug` through the private dashboard proxy. The API requires `X-Nexus-Backup-Token`, compares it using a constant-time comparison, limits the body to 8 KiB and rate limits authenticated reports per source address. `NEXUS_BACKUP_REPORT_TOKEN` must be at least 32 bytes of unpredictable material and exists only in API environment configuration. The single shared credential applies to all configured jobs; this private MVP does not provide per-job tokens or operator accounts.

Each request has a globally unique `eventId`, a stable per-run `attemptKey`, status (`running`, `success`, or `failure`), UTC `startedAt`/`eventAt`, and a `completedAt` for terminal status. Optional duration, byte size, and summary are bounded; summaries are stripped of control characters and common URL/path/credential patterns. The event ledger stores an idempotency fingerprint and receive time. Repeating an identical event ID/payload is acknowledged without a second attempt transition; reusing that ID for different content conflicts. One attempt row is retained per `(job, attemptKey)` while every unique event ID remains in the ledger. A running attempt can advance to its first terminal report; terminal status is not overwritten by delayed or competing terminal reports. Delayed reports for older attempt start times cannot replace a newer job status or last-success time.

The worker evaluates conditions once each normal `CHECK_INTERVAL_MS` cycle (60 seconds by default; it does not start a tight backup polling loop). No reports means unknown, not overdue. Overdue detection is disabled without an expected interval. With a schedule, overdue means the last confirmed success (or, if no success exists, the latest confirmed terminal attempt) is older than expected interval plus grace. Report freshness is calculated from the most recent accepted event; a running-timeout condition is optional per job. Failure, overdue, stale, and running-timeout conditions are persisted separately, and each open, resolve, or disable transition is retained in `backup_condition_events`. Failure and overdue transitions enqueue one outbox notification per transition; a successful subsequent attempt resolves active conditions and enqueues recovery notices. No repeated reminder policy is enabled.

The worker sends backup outbox notifications to ntfy with a bounded timeout and at most five attempts using exponential backoff, then records sent, unconfigured, retrying, or failed outcomes. Failure and overdue events use distinct tags/priorities, as do recovery notices. Up to 20 notifications are processed concurrently after the worker has completed its health checks. If ntfy is absent, backup persistence and condition evaluation continue; outbox entries are marked unconfigured and are eligible for delivery when configuration becomes valid. Ntfy credentials are supplied only to the worker. The API receives configuration booleans and a server URL for safe dashboard status; it does not need the ntfy token or topic.

Backup attempts, idempotency records, condition transitions, and notification outcomes are retained without automatic pruning. Operators should include them in PostgreSQL backups and establish a reviewed retention policy before scaling report volume. There is no migration down script; reverting code should leave the additive schema in place. The dashboard configuration edits monitoring metadata only and never starts, schedules, deletes, or operates on backup files.

### API conventions

- Versioned paths begin `/api/v1`.
- Input uses Zod schemas; errors use `{ error: { code, message, details? } }`.
- `/healthz` reports process health and `/readyz` verifies database reachability.
- Logical-service APIs use `/api/v1/logical-services`; `/api/v1/topology` returns the graph and inventory state.
