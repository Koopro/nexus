# Post-MVP verification

## Local Docker run (2026-10-11)

The isolated `nexus` Compose project was built and started locally. PostgreSQL and API health checks passed, the web dashboard was reachable only at `127.0.0.1:8780`, and no database port was published.

- Drizzle migrations ran against PostgreSQL and the expected tables and open-incident uniqueness index were verified.
- A disposable in-network HTTP target was monitored by the real worker.
- Two failed checks opened one incident; additional failures did not create another incident.
- The incident acknowledgement endpoint recorded its audit metadata.
- Restoring the target produced a healthy observation and resolved the same incident.
- API restart retained service history and incident state, confirming PostgreSQL persistence.

The disposable HTTP container and test service record were removed. `docker compose down` removed only NEXUS containers and its network; the `nexus_postgres` volume was retained intentionally.

ntfy was intentionally disabled (no topic was configured), so external notification delivery was not exercised.

## Milestone 2A local validation

The monitoring implementation was validated locally on 2026-10-11:

- `pnpm -r test`: 8 test files and 18 unit/API tests passed.
- `pnpm test:e2e`: all 3 browser tests passed, including dashboard, infrastructure metrics, collector-unavailable, and API-error states.
- `pnpm -r typecheck`, `pnpm -r lint`, `pnpm exec prettier --check .`, and `pnpm -r build`: passed.
- Migrations and the database schema verifier passed against a newly created, disposable PostgreSQL 17 container; that one test container was stopped and removed afterward.
- `docker compose -p nexus config --quiet`: passed.

The Docker collector and its HTTP API were exercised using mocked Docker responses, including authorization and Docker-unavailable behavior. No real Docker socket was queried by the collector tests, and the Ubuntu host collector was not installed or run on a live server. During Milestone 2A validation, the already-running NEXUS stack remained untouched: no existing containers were stopped, restarted, recreated, or modified.

`docker compose -p nexus config` confirmed that only the web port is published, bound to `127.0.0.1:8780`, and that PostgreSQL has no published port. The collector is not part of the default Compose services. No network/firewall changes or public access were configured.

No Git remote is configured, so remote CI and pushing the resulting commit remain unavailable until the operator provides and verifies the intended remote. The systemd collector unit remains a placeholder template requiring host-specific values and explicit live-deployment approval.

## Milestone 2B service topology

Local validation for Milestone 2B completed on 2026-10-11:

- `pnpm -r test` passed with `NEXUS_TEST_DATABASE_URL` explicitly set to the disposable local PostgreSQL 17 test database. This includes 29 unit/API/database tests, of which 3 exercised PostgreSQL-backed topology persistence.
- `pnpm test:e2e`: all 5 browser regression tests passed, including service creation, explicit resource mapping, dependency editing/removal, node inspection, and empty/unavailable/error states. Test services and inventory were mocked in Playwright.
- `pnpm -r typecheck`, `pnpm -r lint`, `pnpm exec prettier --check .`, and `pnpm -r build`: passed.
- `pnpm --filter @nexus/database migrate` and `pnpm --filter @nexus/database verify`: passed against the disposable PostgreSQL database.
- A separate upgrade test applied the Milestone 2A migrations, inserted pre-existing service, incident, and container records, then applied migration 0003. It passed, preserving the incident and backfilling the Docker resource key from the exact container ID.
- `docker compose -p nexus config --quiet`: passed. The web binding remains `127.0.0.1:8780`; PostgreSQL remains unpublished.

The PostgreSQL-backed topology tests require explicit `NEXUS_TEST_DATABASE_URL` pointing to a local database whose name starts with `nexus_m2b_test`; otherwise they are skipped. Validation used only the named disposable test container/database. No existing NEXUS or homelab containers were modified, no live host collector or Docker socket was accessed, and no production deployment was performed.

Logical-service endpoints are descriptive metadata, not probes. Docker resource mappings are operator-selected; Compose project/service labels form a stable key when available, and other containers use the container ID and require remapping after recreation. Dependency edges are operator-configured and cycle-checked, not automatically discovered or runtime-verified. Stale, missing, and unavailable inventory is represented distinctly, and does not assert a healthy current state.
