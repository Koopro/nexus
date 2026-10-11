# NEXUS

Private homelab operations dashboard: configured HTTP(S) health checks, persistent observations and incidents, read-only host/Docker and network reachability monitoring, operator-configured service topology, and backup-result visibility with optional ntfy notifications. NEXUS observes backup outcomes; it does not run, schedule, move, or restore backups.

## Run privately

Copy `.env.example` to `.env` and set both `POSTGRES_PASSWORD` and `NEXUS_ADMIN_PASSWORD`. Use a URL-safe random database password and an administrator password of at least 32 bytes. Sign in at `http://127.0.0.1:8780`; the dashboard and API reject unauthenticated application requests. The password is required at API startup and is never built into the frontend. Then run `docker compose -p nexus up --build -d`.

The stack publishes only the dashboard on loopback. PostgreSQL, API, and worker are isolated from the host network; no Docker socket is mounted. Logical services, observed Docker resources, configured service dependencies, and reported backup jobs are separate concepts. Backup reports require a dedicated shared credential; no real backup integrations or notification topics are preconfigured. See [deployment instructions](docs/DEPLOYMENT.md), [architecture](docs/ARCHITECTURE.md), [project plan](docs/PROJECT_PLAN.md), [security notes](docs/SECURITY.md), and the [Milestone 3A audit report](docs/SECURITY_AUDIT_M3A.md).

Network monitoring is configured per explicit host/endpoint and supports bounded DNS, TCP-connectivity, and HTTP(S) HEAD checks. It does not scan networks or configure devices. ICMP and device-specific telemetry are currently unsupported/unverified.

Configure a backup job in the dashboard, then have an existing backup workflow report its result to `POST /api/v1/backup-reports/:slug` using the private web endpoint and `X-Nexus-Backup-Token`. Reports are observational only; NEXUS never runs backup commands. See the deployment guide for the report payload, idempotency behavior, ntfy settings, and limitations.

## Development checks

`pnpm install && pnpm format:check && pnpm lint && pnpm typecheck && pnpm test && pnpm build`
