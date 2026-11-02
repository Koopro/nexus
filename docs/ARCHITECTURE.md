# Architecture

NEXUS is a pnpm modular monolith.

```
Browser ──> web (Next.js) ──> api (Fastify) ──> PostgreSQL <── worker
                                                                │  │
                              monitored HTTP, TCP, DNS targets <┘  ├─> ntfy
                                                                   └─> collector (host, Unix socket)
Backup workflow ──> web ──> api                                         │
                                                                   /proc, Docker API (read-only)
```

| Package                 | Responsibility                                               |
| ----------------------- | ------------------------------------------------------------ |
| `apps/web`              | Dashboard. No database access; all data comes through `/api` |
| `apps/api`              | REST routes, validation, authentication                      |
| `apps/worker`           | All scheduled work: probes, evaluation, delivery, retention  |
| `apps/collector`        | Host process: read-only metrics and Docker inventory         |
| `packages/contracts`    | Zod schemas, shared types, destination policy                |
| `packages/database`     | Schema, migrations, and all data operations                  |
| `packages/integrations` | ntfy client                                                  |

## API conventions

Paths begin `/api/v1`. Input is validated with Zod. Errors use
`{ error: { code, message, details? } }`. `/healthz` reports liveness, `/readyz` database reachability.
Lists that can grow are paged with `limit` and a `before` cursor, returning `nextBefore`.

## Worker

The worker runs independent task loops, each on its own timer. A task never overlaps itself, and a
slow or failing task cannot delay another.

| Task                    | Interval            | Work                                                           |
| ----------------------- | ------------------- | -------------------------------------------------------------- |
| `heartbeat`             | 30 s                | Proves liveness to the dashboard and the container healthcheck |
| `collector`             | `CHECK_INTERVAL_MS` | Snapshot, Docker state, logical-service incidents              |
| `service-checks`        | `CHECK_INTERVAL_MS` | Due HTTP checks, 10 at a time                                  |
| `network-checks`        | `CHECK_INTERVAL_MS` | Due targets, claimed 5 at a time                               |
| `backup-evaluation`     | `CHECK_INTERVAL_MS` | Failure, overdue, stale, and timeout conditions                |
| `notification-delivery` | `CHECK_INTERVAL_MS` | Outbox delivery for every subject, 20 at a time                |
| `retention`             | 1 h                 | Bounded history pruning                                        |

Each task records its result in `component_status`, which is how monitoring failures stay visible.
Three consecutive failures open a warning incident. The dashboard treats the worker as stale after 120
seconds of silence. A stopped worker cannot report itself, so that state is computed when read.

Shutdown stops timers, stops claiming new probes, drains in-flight work, then closes the pool.
PostgreSQL connections have connect and statement timeouts, so a stalled database cannot hang a task.

Network targets are claimed in small batches with `FOR UPDATE SKIP LOCKED`. A claim expires after the
target timeout plus 30 seconds, which recovers from a crash mid-probe. One worker is expected. Service
checks are not claimed, so a second worker would duplicate them.

## Incidents

`incidents` is the single ledger. Every module opens and resolves incidents in the same transaction as
the state change that caused them, with one notification per transition in the same outbox.

| Subject         | Opens when                               | Severity                           |
| --------------- | ---------------------------------------- | ---------------------------------- |
| HTTP service    | Consecutive failures reach the threshold | Critical                           |
| Network target  | Consecutive failures reach the threshold | Critical                           |
| Backup job      | A condition activates                    | Critical for failure, else warning |
| Logical service | Fresh inventory shows it unhealthy       | Critical                           |
| Component       | Three consecutive task failures          | Warning                            |

Partial unique indexes allow one open incident per subject, so concurrent paths cannot duplicate one.
Backup conditions remain the detector, and incidents are the record.

`resolved_reason` separates `recovered` from `monitoring_disabled` and `operator`. Disabling monitoring
never claims a recovery. Stale inventory neither opens nor resolves logical-service incidents, because
it proves nothing. After operator resolution, a persisting fault opens a new incident.

Affected services are found by following configured dependents from the incident's logical service.
That means services an operator said depend on this one, never discovered runtime dependencies.

## Overall health

`deriveOverallHealth` in `packages/database/src/overview.ts` is the single definition.

| State         | Means                                                                                 |
| ------------- | ------------------------------------------------------------------------------------- |
| `critical`    | A critical incident is open. Outranks everything, since it was recorded as true       |
| `unknown`     | Worker silent, nothing monitored, or results missing, and nothing worse is known      |
| `degraded`    | A warning incident, a sub-threshold fault, collector failure, or failed notifications |
| `operational` | Worker alive, something monitored, every item current and healthy                     |

Unconfigured modules are left out and shown as "Not configured". Logical services without health data
stay `unknown` and do not block `operational`, since they are descriptive.

## Freshness

| Data            | Stale after                                         |
| --------------- | --------------------------------------------------- |
| HTTP service    | Three intervals, at least 180 seconds               |
| Network target  | The target's configured threshold                   |
| Host and Docker | `NEXUS_INFRASTRUCTURE_MAX_AGE_SECONDS`, default 180 |
| Backup job      | The job's stale threshold                           |
| Worker          | 120 seconds                                         |

## Services and topology

`services` are HTTP checks. `logical_services` are the operator's registry. A check, a network target,
and a backup job can each link to a logical service, which is how incidents find what they affect.

A mapping connects a logical service to a Docker resource key. Compose labels give a key that survives
container recreation. Other containers use their exact ID and need remapping when recreated.

A logical service is `healthy` only when every mapped resource is freshly observed, running, and passing
a Docker healthcheck. Running without a healthcheck stays `unknown`. A mapped resource missing from
fresh inventory is `degraded`. Stale or unavailable inventory is reported as such, never as healthy.

Dependencies are directed edges, A depends on B. A cycle check runs under a transaction advisory lock,
with foreign keys, a self-edge check, and a unique pair index behind it.

## Backups

Reports are authenticated, size-limited, rate-limited, and idempotent by event ID. Each run has one
attempt row. A terminal report always ends a running attempt, and a terminal status is never replaced.
A late report for an old run cannot change current status.

Failure state follows the latest finished run, so a run that has only started does not clear it.

## Notifications

`backup_notification_outbox` carries every notification, despite its historical name. Rows are created
in the same transaction as the incident change. Delivery claims rows with `SKIP LOCKED`, allows five
attempts with exponential backoff up to 30 minutes, and fails rows stranded by a crash. Delivery is
at-least-once.

## Integrations

There is no plugin framework. Each integration is a typed function behind the module that needs it:
`notifyNtfy` for notifications, `collectInfrastructure` for host data, and `NetworkTelemetryAdapter` in
`apps/worker/src/network.ts` for future read-only device telemetry. No vendor adapter is registered.
Add one only after verifying a documented read-only interface for the exact hardware and firmware.

## Data

Migrations are hand-written SQL in `packages/database/drizzle`, applied by the `migrate` job. An
integration test compares `schema.ts` with the migrated database, because no Drizzle snapshots exist.
Retention is described in [RECOVERY.md](RECOVERY.md#retention).

## Deployment

Compose project `nexus`: `db`, `migrate` (one-shot), `api`, `worker`, `web`. See
[DEPLOYMENT.md](DEPLOYMENT.md). Images are built from esbuild bundles and the Next.js standalone output.

## Limits

One host, one worker, one API replica. Host network counters are cumulative and may double-count
virtual interfaces. Latency is one observation, not throughput or packet loss. ICMP, SNMP, and vendor
telemetry are not implemented.
