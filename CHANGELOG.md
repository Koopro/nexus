# Changelog

## 1.0.0-rc.1

First release candidate. Software-complete and verified on disposable infrastructure. No live
integration has been exercised, so this is not yet 1.0.0. See [docs/VERIFICATION.md](docs/VERIFICATION.md).

### Upgrading

Migration `0007_unified_operations` adds columns and tables, backfills incident titles and links, and
raises active backup conditions as incidents. Back up first. There is no down migration.

Behavior changes:

- Migrations run in a dedicated `migrate` job instead of at API start.
- HTTP checks now follow the network destination policy. A saved URL using a refused address or port
  shows `Destination blocked by policy`.
- `GET /api/v1/incidents` returns `{ data, nextBefore }` with enriched rows and is paged. Default limit 50.
- ntfy delivery uses JSON publishing.
- The collector requires a token of at least 32 bytes and can serve a Unix socket.
- API restarts now end sessions, because sign-out revocation lives in API memory.
- History retention is on by default. See [docs/RECOVERY.md](docs/RECOVERY.md#retention).

### Added

- Overview with a single definition of overall health, attention list, and 24-hour activity.
- Navigation and dedicated pages for every module.
- One incident ledger across services, network targets, backups, logical services, and monitoring
  components, with severity, operator resolution, delivery state, and configured dependents.
- Worker self-monitoring through `component_status`, with incidents for repeated task failure.
- Notification delivery history and a system status page.
- HTTP check editing, disabling, deletion, and logical-service links.
- Retention, startup configuration validation, security headers.
- Backup reporter script, deployable collector unit, Unix socket overlay, scale check, real-stack E2E.

### Security

- Upgraded Next.js for a critical remote code execution in image optimization, and disabled the unused
  optimizer entirely.
- Upgraded Drizzle ORM (SQL injection), Zod to 4 (memory exhaustion), Fastify, PostCSS, and fast-uri.
- Added a Content-Security-Policy and related headers, and hardened container privileges.

### Fixed

- A first install could fail because the database healthcheck passed during PostgreSQL initialization.
- Resolved incidents were counted and displayed as open.
- A stale last result, or a dead worker, read as healthy.
- One failed persist aborted the worker cycle, skipping network checks and all notification delivery.
- `GET /api/v1/network/overview` returned 400 for any real target, so the Network page never worked
  against a real database. Mocked tests had hidden this.
- HTTP checks by hostname always failed on Node 20 and later, because the pinned lookup ignored the
  `all` option. Tests had used IP literals only.
- Backup failures "recovered" when the next run merely started, sending a false recovery.
- A terminal report with the same timestamp as its running report was dropped, stranding the attempt.
- Outbox rows claimed for the last time before a crash stayed `retrying` forever.
- ntfy titles outside Latin-1 failed every attempt.
- The containerized worker could not reach the collector at all.
- Runtime images needed a network download to start, and SIGTERM never reached the process.
- Malformed JSON returned HTTP 500.
- HTTP checks could target NEXUS internals, loopback, and link-local metadata addresses.
- Collector token comparison was not constant-time.
- Integration tests skipped silently in CI and collided when run in parallel.
