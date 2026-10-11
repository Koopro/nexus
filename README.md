# NEXUS

Private homelab operations dashboard: configured HTTP(S) health checks, persistent observations, threshold-based incidents, acknowledgement, recovery, optional ntfy notifications, read-only host/Docker monitoring, and an operator-configured logical-service topology.

## Run privately

Copy `.env.example` to `.env`, replace `POSTGRES_PASSWORD` with a long random value, then run `docker compose -p nexus up --build -d`. Open `http://127.0.0.1:8780`.

The stack publishes only the dashboard on loopback. PostgreSQL, API, and worker are isolated from the host network; no Docker socket is mounted. Logical services, observed Docker resources, and configured service dependencies are separate concepts; topology relationships are never inferred from infrastructure signals. See [deployment instructions](docs/DEPLOYMENT.md), [architecture](docs/ARCHITECTURE.md), [project plan](docs/PROJECT_PLAN.md), and [security notes](docs/SECURITY.md).

## Development checks

`pnpm install && pnpm format:check && pnpm lint && pnpm typecheck && pnpm test && pnpm build`
