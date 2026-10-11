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

## Milestone 2C backup visibility and notifications

Milestone 2C verification used a dedicated disposable PostgreSQL 17 container and databases bound only to `127.0.0.1:6970`. The normal migration runner and schema verifier passed on a newly created empty database. A separate upgrade database applied migrations 0000-0003, inserted a pre-existing service, health observation, open incident, Docker container, logical service, and resource mapping, then applied migration 0004. Verification confirmed those rows survived and the existing Docker resource key was backfilled; the new backup condition-event table and indexes were present.

- `pnpm -r test` passed: 53 unit/API/database tests, including PostgreSQL-backed backup idempotency, persistence across database clients, out-of-order reports, server-receipt freshness, failure recovery, condition transition history, notification outbox, and existing service-topology regressions.
- `pnpm test:e2e` passed: all 7 browser tests, including backup-job configuration, mocked report ingestion, attempt history, failure/recovery, overdue/stale states, and API error handling. No external notification was sent.
- `pnpm -r typecheck` passed.
- `pnpm -r lint` and `pnpm exec prettier --check .` passed.
- `pnpm -r build` passed, including the optimized Next.js production build.
- `docker compose -p nexus config --quiet` passed. The resolved configuration publishes only `127.0.0.1:8780` for the web dashboard; PostgreSQL has no published port.
- `git diff --check` passed.

The notification adapter was exercised against injected fetch and an in-process local mock ntfy HTTP server, including success, authorization/server errors, timeouts, and unconfigured behavior. Reporting/API tests cover missing and invalid credentials, request-size and rate limits, validation, idempotency, and secret redaction. No real backup workflow, backup target, ntfy topic, ntfy server, live Docker socket, or Ubuntu collector was accessed. The reporting integration and ntfy configuration therefore still require operator setup and private-route review. The test container was disposable; no existing homelab containers or services were changed.

## Milestone 2D network observability (2026-10-12)

Validation used a disposable PostgreSQL 17 container bound only to `127.0.0.1:6971` and databases named with the required `nexus_m2d_test` prefix. The standard migration runner and schema verifier passed on an empty database through migration 0005. An upgrade database applied migrations 0000-0004, then received fixture service, health-history, open-incident, Docker-resource, logical-service, backup-job, and outbox records before migration 0005 was applied. The verifier passed afterward and SQL checks confirmed all fixture records and the Docker resource key remained intact.

- `pnpm -r test`: passed with 63 tests; 17 database integration cases for suites requiring milestone-specific databases were skipped.
- `pnpm --filter @nexus/database exec vitest run src/network.integration.test.ts` with `NEXUS_TEST_DATABASE_URL` set to the disposable test database: all 7 PostgreSQL-backed network integration tests passed, including thresholded incident open/recovery, stale state, disabled targets, concurrent parent-cycle rejection, history retention, and atomic probe claims.
- `pnpm test:e2e`: all 9 browser regression tests passed, including both network-target flows. Network API responses and observations were mocked in Playwright.
- `pnpm -r typecheck`, `pnpm -r lint`, `pnpm exec prettier --check .`, and `pnpm -r build`: passed.
- `git diff --check`: passed.
- `docker compose -p nexus config --quiet`: passed. Resolved Compose configuration publishes only `127.0.0.1:8780:3000`; the database has no published port.

Probe tests used injected DNS/TCP results and one local HTTP mock server to verify HEAD handling, redirect rejection, timeout/error classification, address pinning policy, and blocked destinations. No subnet discovery or live device/host probes were performed. No Starlink Mini, TL-SG108E, or Cudy AP3600 telemetry interface was verified; no ICMP, packet-loss, throughput, SNMP, or vendor telemetry is implemented. No live Ubuntu collector, Docker socket, homelab service, real ntfy topic, or notification delivery was accessed. The local test database container was disposable; the normal Compose project was not started or modified.
