# NEXUS Project Plan

## Current release: Milestone 1 MVP

Implemented: monorepo foundations, versioned API, PostgreSQL/Drizzle schema and migrations, configured HTTP checks, bounded worker execution, history, deduplicated incidents, acknowledgement/recovery, optional ntfy notifications, dark dashboard, Compose deployment, and automated tests.

Local validation note: source checks, unit/API tests, production web build, Compose-file validation, browser smoke test, and isolated Docker integration verification have been run. CI provisions a disposable PostgreSQL instance, runs migrations, and verifies the expected schema. See `docs/VERIFICATION.md` for the live verification evidence.

Deferred deliberately: host/Docker/Home Assistant integrations, network topology, Minecraft operations, authentication, and public exposure. These belong to later milestones after the MVP is operated privately.

## Acceptance runbook

1. Copy `.env.example` to `.env`, add an explicit service in the dashboard/API, and run `docker compose -p nexus up --build`.
2. Run migrations with `docker compose -p nexus exec api pnpm db:migrate` (the API entrypoint also performs this automatically).
3. Observe the configured target in the dashboard and its persisted history.
4. Point a test-only target at a failing endpoint to open a single incident after its threshold; restore it to resolve the incident.

## Decisions

- Local development uses an isolated Compose project and `127.0.0.1:8780` only.
- No Docker socket is mounted. The database has no published port.
- Checks execute only configured HTTP(S) URLs with timeout and redirect limits.
