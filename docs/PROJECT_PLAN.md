# NEXUS Project Plan

## Current release: Milestone 2A — read-only infrastructure monitoring

Milestone 1 remains the preserved, verified baseline in commits `89f82b4` and `eb9fdd0`. Milestone 2A adds an optional Ubuntu host collector, read-only Docker inventory, persisted host metrics and container state, API availability/freshness reporting, and NOC dashboard metrics. Host/Docker collection is opt-in and is not started by the Compose stack.

Validation and deployment status is recorded in `docs/VERIFICATION.md`. Live Ubuntu installation, any production rollout, and any network/firewall change require separate explicit approval. This development session must not install or start the collector on the live host.

Deferred deliberately: network topology/configuration, Minecraft operations, Home Assistant, authentication, public access, and collector deployment to the live Ubuntu host.

The separate collector is required for accurate host metrics because a normal container sees its own namespaces. It exposes authenticated snapshots only; no Docker lifecycle actions or logs are supported. The dashboard and API receive persisted samples without Docker socket access. The Docker Engine socket remains root-equivalent; use an allow-listed host proxy where available.

No GitHub remote is configured locally. Configure and verify the intended remote before using remote CI or pushing; do not overwrite existing Git history.

## Acceptance runbook

1. Copy `.env.example` to `.env`, choose a unique database password, and run `docker compose -p nexus up --build` only in a reviewed local environment.
2. Run migrations with `docker compose -p nexus exec api pnpm db:migrate` (the API entrypoint also performs this automatically).
3. Observe the configured target in the dashboard and its persisted history.
4. Point a test-only target at a failing endpoint to open a single incident after its threshold; restore it to resolve the incident.
5. For host metrics, deploy the collector only after explicit approval, use a private authenticated route, and verify the collector's Docker socket access boundary.

## Decisions

- Local development uses an isolated Compose project and `127.0.0.1:8780` only.
- No Docker socket is mounted in the default stack. The database has no published port.
- Checks execute only configured HTTP(S) URLs with timeout and redirect limits.
- The collector is a separate host process, defaults to loopback binding, and is not deployed automatically.
- No public access, network configuration, or Minecraft server management is part of Milestone 2A.
