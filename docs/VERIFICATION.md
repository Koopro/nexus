# Verification

## Local code checks

Run from the repository root after `pnpm install`:

```text
pnpm exec prettier --check .
pnpm -r lint
pnpm -r typecheck
pnpm -r test
pnpm test:e2e
pnpm -r build
```

`pnpm -r test` runs unit/API tests. Database integration files skip when `NEXUS_TEST_DATABASE_URL` is absent. To enable them, point it only at a local disposable PostgreSQL database whose name starts with the relevant test prefix (`nexus_m2b_test`, `nexus_m2c_test`, `nexus_m2d_test`, or `nexus_m3a_test`). Apply migrations first. Never point test environment variables at production, homelab, tunneled, or valuable databases. M3A adds integration coverage for concurrent service failures, incident deduplication/recovery, and transactional outbox events.

The Playwright suite uses local web/API mocks and fake authentication state; the authentication-gate test mocks login success. It does not send notifications, probe production targets, contact vendor devices, or access a live Docker socket.

## Compose boundary check

`docker compose config` parses/interpolates configuration without starting or recreating services. Supply fake values only in the current shell (not a real `.env`) and confirm the output has one web binding at `127.0.0.1:8780`, no PostgreSQL `ports`, no `privileged` setting, and no Docker socket mount. This check does not contact the Docker daemon.

## Migration upgrade and data-preservation check

Use a local disposable PostgreSQL database named with the `nexus_m3a_test` prefix. To verify an upgrade, apply migrations through `0005_network_observability.sql`, insert representative test-only rows for existing health/incident, host/container, topology, backup/outbox, and network-observation tables, then run the normal migration command to apply `0006_security_operational_readiness`. Re-query the known rows and verify the new service outbox column, subject constraint, event types, and unique transition index. Do not use an existing homelab volume.

## Backup and restore check

The repeatable disposable-database verifier is [scripts/verify-db-restore.ps1](../scripts/verify-db-restore.ps1). Its exact environment-variable allowlist and preconditions are documented in [deployment operations](DEPLOYMENT.md#database-backup-and-restore-verification). It requires local PostgreSQL client utilities, a fully migrated disposable source DB and an empty disposable target DB; it refuses non-loopback hosts or database names outside the M3A prefixes, compares migration history and all persistent core-table row counts, and removes only its own temporary dump directory.

## M3A execution record

Completed in this audit:

- `pnpm exec prettier --check .` — passed.
- `pnpm -r lint` — passed across all workspace packages.
- `pnpm -r typecheck` — passed across all workspace packages.
- `pnpm -r test` — passed: 74 tests; 18 PostgreSQL integration tests skipped.
- `pnpm test:e2e` — passed: 10 Playwright tests with local mocks.
- `pnpm -r build` — passed, including the optimized Next.js build and API/worker/collector/database/contracts builds.
- Static `docker compose config --format json` validation with fake in-process secrets — passed; web is bound to `127.0.0.1:8780`, PostgreSQL is unpublished, and no Docker socket mount was found. No containers were started and the Docker daemon was not accessed.
- `scripts/verify-db-restore.ps1` — PowerShell syntax parsing passed.

Not run: PostgreSQL integration/migration-upgrade checks and backup/restore execution. No local `pg_dump`, `pg_restore`, or `psql` utilities or approved disposable PostgreSQL instance were available. The restore verifier therefore has not been exercised against a database. Live container privileges, real credentials, production restore readiness, host-agent deployment, actual ntfy delivery, and network-device telemetry were not accessed or tested.
