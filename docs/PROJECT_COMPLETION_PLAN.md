# NEXUS project completion plan

Audit baseline: `main` at `18e8673`, plus uncommitted Milestone 3A.1 work. No Git remote exists.
This file records what the audit found and what "finished" means for the first stable release.
Status of each item is updated as work lands. Exact results live in
[VERIFICATION.md](VERIFICATION.md).

## Audit starting point

| Check                                     | Result at baseline                                                                                                                   |
| ----------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------ |
| Format and lint                           | Failed on uncommitted `verify-m3a1-upgrade.ts`                                                                                       |
| Type check and production build           | Passed                                                                                                                               |
| Unit tests                                | One collector test exceeded its timeout under load; the `pnpm -r test` run then stopped                                              |
| PostgreSQL integration tests              | Never executed before this audit; skipped silently in CI as well. First run: 3 failures from suites sharing one database in parallel |
| Migration upgrade, backup/restore (M3A.1) | Never executed before this audit. Now passed on disposable PostgreSQL 17                                                             |
| E2E                                       | 10 Playwright tests, every API response mocked, including sign-in. No test exercised a real API, database, or worker                 |
| Container images                          | Compose config was validated statically only; images had never been proven to run correctly                                          |

## Feature-completeness matrix at audit

Live verification means real infrastructure. "Disposable" means disposable local PostgreSQL or containers.

| Feature                     | Implementation                                               | Tests                         | Live verification | Status                                |
| --------------------------- | ------------------------------------------------------------ | ----------------------------- | ----------------- | ------------------------------------- |
| Monorepo and package layout | Sound; clear package boundaries                              | Type check                    | n/a               | Complete                              |
| Configuration validation    | Scattered; `Number()` on raw env, invalid values hidden      | Partial                       | None              | Partial                               |
| Migrations                  | Explicit SQL, no drift check against `schema.ts`             | Disposable upgrade now passes | None              | Mostly complete                       |
| Administrator auth          | Strong secret, revocation, CSRF, throttling                  | API tests, mocked in E2E      | None              | Mostly complete                       |
| HTTP service checks         | Works, but no destination policy, cannot edit or remove      | Unit                          | None              | Partial                               |
| Docker inventory            | Allow-listed paths, tolerant parsing                         | Mocks only                    | None              | Requires explicit deployment approval |
| Ubuntu host metrics         | Correct parsers                                              | Fixture strings               | None              | Requires explicit deployment approval |
| Collector transport         | Containerised worker cannot reach the documented endpoint    | Unit                          | None              | Broken                                |
| Collector packaging         | Unit requires full checkout, pnpm and dev dependencies       | None                          | None              | Partial                               |
| Service registry            | Sound; used by backups and network, not by HTTP checks       | Integration                   | None              | Partial                               |
| Topology                    | Direction, cycles, staleness correct                         | Integration, mocked E2E       | None              | Mostly complete                       |
| Backup ingestion            | Authenticated, idempotent, bounded                           | Integration                   | None              | Mostly complete                       |
| Backup conditions           | False recovery when the next run merely starts               | Integration missed it         | None              | Broken                                |
| Notification outbox         | Durable, but rows can strand; non-Latin-1 titles always fail | Integration                   | None              | Partial                               |
| ntfy                        | Works against mock for ASCII titles                          | Unit with mock                | None              | Requires external configuration       |
| Network checks              | Good policy; a single persistence error aborts the batch     | Unit, integration             | None              | Partial                               |
| Incident lifecycle          | Services and network only; backups use a parallel system     | Unit, integration             | None              | Partial                               |
| Dashboard                   | One long page; resolved incidents counted and shown as open  | Mocked E2E                    | None              | Broken                                |
| Worker reliability          | One error skips delivery; dead worker is invisible           | Scheduler unit test           | None              | Broken                                |
| Data retention              | None; observations grow without bound                        | None                          | None              | Not implemented                       |
| Backup reporter client      | Documentation curl example only                              | None                          | None              | Partial                               |
| Container images            | Runtime needs corepack download; `sh` PID 1 drops SIGTERM    | Static config check           | None              | Broken                                |
| CI                          | Skips integration tests; no remote exists                    | n/a                           | None              | Partial                               |

## Architecture assessment

Strengths: strict package boundaries, Zod contracts, transactional state changes, partial unique
indexes for deduplication, durable outbox, a careful network destination policy, explicit honesty
about what is configured versus observed.

Weaknesses: one worker loop couples unrelated work; two incident concepts; two "service" concepts
with no link; no self-monitoring; dashboard reads several unrelated endpoints and derives health in
the browser; runtime images carry TypeScript, dev dependencies and a package manager.

## Priorities

### P0: must fix before release

1. [x] Execute M3A.1 upgrade, restore, and integration verification.
2. [x] Dashboard counts and labels resolved incidents as open; `Service #null` for network incidents.
3. [x] Stale or never-checked data reads as healthy; a dead worker is invisible.
4. [x] One failed service persist aborts the cycle: network checks and all notification delivery are
       skipped. One disabled target aborts its network batch. A failed backup evaluation blocks
       delivery of unrelated notifications.
5. [x] Backup failure "recovers" when the next run reports `running`, sending a false recovery.
6. [x] A terminal report with the same `eventAt` as its running report is dropped, stranding the
       attempt in `running`.
7. [x] Outbox rows claimed for the fifth time before a crash stay `retrying` forever.
8. [x] ntfy titles outside Latin-1 fail every attempt and are lost.
9. [x] HTTP service checks have no destination policy: `http://db:5432`, loopback, and link-local
       metadata addresses are accepted, unlike network targets.
10. [x] The collector is unreachable from the containerised worker: HTTP is allowed for loopback only,
        and loopback inside the worker is the worker.
11. [x] Runtime containers: `USER node` needs corepack to fetch pnpm at start, and `sh -c` as PID 1
        does not forward SIGTERM, so "graceful shutdown" never ran in a container.
12. [x] Backup failures and monitoring outages raise no incident.
13. [x] Unbounded `/api/v1/incidents` and unbounded history growth.
14. [x] Malformed JSON and unsupported media types return HTTP 500.
15. [x] Collector bearer comparison is not constant-time and has no strength requirement.
16. [x] CI skips database tests without failing.

### P1: required for a complete release

- Unified overview API and NOC overview: global state, affected services, attention list.
- Navigation with dedicated pages for each module.
- Full incident lifecycle: severity, title, acknowledgement, operator resolution, history, filters,
  delivery state, affected services.
- HTTP check edit, disable, delete, and link to a logical service.
- Notification delivery history; system status and configuration page.
- Independent worker task loops, component health, startup configuration validation.
- Expired sessions return the operator to sign-in instead of showing data errors.
- Security headers; hardened Compose (read-only root, dropped capabilities, explicit migration job).
- Deployable collector bundle, systemd unit, and Compose overlay over a Unix socket.
- Tested backup reporter script.
- Real-stack E2E: real images, API, worker, PostgreSQL, mock ntfy, synthetic targets.
- Scale test at homelab size; schema drift check; complete operations documentation.

### P2: important improvements, not release blockers

- Host-threshold incidents such as low disk.
- Least-privilege PostgreSQL application role.
- Topology graph level-of-detail at very large sizes.
- Latency charts and time-range selection.
- Persistent sessions that survive API restart.
- Scoped per-job backup tokens.

### P3: future

- Multi-host collectors, vendor telemetry once a documented interface is verified, ICMP, SNMP,
  automation, predictive analytics.

## Decisions

- **Backup conditions stay the detector, incidents become the ledger.** A condition transition opens
  or resolves one incident in the same transaction, so there is one incident system.
- **Worker work is split into independent task loops.** A slow probe batch cannot delay notifications.
- **Host collector transport is a Unix socket.** It needs no TLS, no bridge-network bind, and no
  firewall change. The bearer token is still required.
- **Runtime images hold bundled JavaScript only.** No package manager, TypeScript, or dev dependencies.
- **MFA is delegated.** The loopback deployment has a single high-entropy secret. Remote access must
  sit behind Cloudflare Access MFA. Building TOTP would add secret storage and recovery paths without
  reducing risk at the loopback boundary.
- **Retention is on by default and configurable.** Observation tables otherwise grow without bound.
- **Version 1.0.0-rc.1.** The software is feature-complete, but no live integration has been verified,
  so a final 1.0.0 is not yet honest.

## Definition of finished

Software-complete: all P0 and P1 items above, verified locally or on disposable infrastructure, with
a clean working tree. Live integrations remain a separate approval-gated step and are listed in
[DEPLOYMENT.md](DEPLOYMENT.md).
