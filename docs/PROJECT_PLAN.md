# NEXUS Project Plan

## Current release: Milestone 2B — service mapping and dependency visualization

Milestone 1 and Milestone 2A are preserved in commits `89f82b4`, `eb9fdd0`, and `e67eb2f8fdb292d0402e28d4d70c346307829958`. Milestone 2B adds operator-managed logical services, explicit resource mappings to observed Docker inventory, directed service dependencies with cycle prevention, and an interactive topology view. These records do not create or control infrastructure.

The Milestone 2A collector remains optional and is not started by Compose. Live Ubuntu installation, production rollout, and network/firewall changes require separate explicit approval.

Dependencies are configured documentation; NEXUS does not infer or runtime-verify them. A mapped Docker resource is healthy only when it is freshly observed running with an explicit healthy Docker healthcheck. Missing or unconfigured health information remains unknown; stale or unavailable inventory is never presented as current.

Deferred deliberately: runtime dependency discovery, multi-host resource scoping, network topology/configuration, Minecraft operations, Home Assistant, authentication, public access, and collector deployment to the live Ubuntu host.

No GitHub remote is configured locally. This does not block local implementation or commits. Configure and verify the intended remote before remote CI or pushing; do not overwrite existing Git history.

## Acceptance runbook

1. Do not start or update the checked-in Compose project on a host that already runs NEXUS or other homelab workloads without explicit deployment approval. Use only an isolated test database or a separate host for verification; a full local stack requires reviewed unique project, network, volume, and loopback port names.
2. Apply migrations only to the intended disposable or approved NEXUS database (the API entrypoint also performs this automatically).
3. Observe explicitly configured health-check targets in the dashboard and their persisted history.
4. Use Service topology to add logical services, explicitly map currently observed resources, and configure directed dependency edges.
5. For host metrics, deploy the collector only after explicit approval, use a private authenticated route, and verify the collector's Docker socket access boundary.

## Decisions

- Local development uses an isolated Compose project and `127.0.0.1:8780` only.
- No Docker socket is mounted in the default stack. The database has no published port.
- Checks execute only configured HTTP(S) URLs with timeout and redirect limits.
- Logical services, observed Docker resources, and configured dependencies are distinct. The optional logical-service endpoint is informational.
- Compose project/service labels give a recreation-stable Docker resource key; other containers use exact IDs and require explicit remapping after recreation.
- No public access, network configuration, runtime dependency discovery, or Minecraft server management is part of Milestone 2B.
