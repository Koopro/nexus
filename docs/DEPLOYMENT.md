# Deployment and operations

## Private deployment

From this repository, copy `.env.example` to `.env`, choose a unique database password, then run:

```sh
docker compose -p nexus up --build -d
```

This command creates or updates the `nexus` Compose project and may recreate its containers. Do not run it against an existing NEXUS or homelab installation without explicit deployment approval and a verified backup. For isolated evaluation, use a separate host or a reviewed Compose override with unique project, network, volume, and loopback port names; do not share or reconfigure existing resources. The web port is bound to `127.0.0.1:8780`, and PostgreSQL is not published.

## Optional infrastructure collector

Host and Docker metrics require the separate `@nexus/collector` process to run on the monitored Ubuntu host. A host process is necessary to read host `/proc`, root filesystem capacity, uptime, network counters, and the local Docker Engine inventory; a containerized collector would report its own namespaces. The collector uses procfs/statfs for host metrics and only Docker container-list/inspect GET endpoints for inventory. Network metrics are cumulative non-loopback interface counters, not rates or guaranteed physical-link totals.

The collector is not started by Compose. It binds to `127.0.0.1:3010` by default and requires a `NEXUS_COLLECTOR_TOKEN`; the worker also requires that token when `NEXUS_COLLECTOR_URL` is set. Keep the token secret. The worker accepts HTTP only for loopback URLs and requires HTTPS for any remote collector; provide trusted certificates. Do not set a collector URL or change the bind address until the private route and firewall policy have been reviewed. Do not expose the collector publicly. Redirects are rejected, and requests have bounded timeouts. Without a configured collector, host/Docker monitoring remains unavailable while service health checks continue normally.

The default Docker socket grants root-equivalent access, even to a collector whose implementation only performs read-only requests. Prefer a host-side socket proxy restricted to `GET /containers/json` and `GET /containers/{id}/json`, granting the collector access only to that proxy socket. If direct socket access is unavoidable, use a dedicated local collector account and treat it as privileged; the service template grants only the configured socket group. Never add the Docker socket to NEXUS web/API containers.

`deploy/nexus-collector.service` is a template, not a ready-to-install unit. Replace its user, group, repository path, package-manager path, environment-file path, and socket-group placeholders using values discovered on the monitored host. Create a dedicated service account, provide an environment file with a unique token, and validate the unit before installation. Installing or starting it on a live Ubuntu host requires separate explicit approval. No host paths, IP addresses, container names, or credentials are assumed by the deployment instructions.

## Repository remote prerequisite

No Git remote is configured in the local repository. Configure and verify the intended GitHub remote before relying on remote CI or pushing these local commits; repository ownership, URL, branch, and access credentials must be supplied by the operator. Do not replace or force-push existing history.

## Logical services and topology

After migrations are applied, open the private dashboard's Service topology section and add operator-defined logical services. Choose a stable lowercase slug, then optionally add descriptive category, tags, environment, and an informational HTTP(S) endpoint. The endpoint is not probed. Select a resource only from currently available Docker inventory; mappings cannot be created when inventory is stale or unavailable.

When a container has the standard Compose project and service labels, NEXUS uses that pair as its resource key so replacement container IDs can remain associated with the same configured logical service. Other containers use their exact container ID; replace the mapping after recreation. Review the displayed key before saving; no container is selected or associated automatically.

Select a logical service and add explicit “this service depends on” relationships. Arrows point from a dependent service to its configured dependency. The database rejects duplicate and self-edges, and the API rejects cycles. The graph documents operator intent; it does not discover or test runtime dependencies. An accessible service list is also provided.

Stale or unavailable Docker inventory is marked and never produces a healthy logical-service status. A running container without a Docker healthcheck remains unknown rather than being declared healthy. This aggregation describes mapped container observations only; it does not include the separate Milestone 1 URL checks or verify application-level behavior.

## Backup and recovery

Back up with `docker compose -p nexus exec -T db pg_dump -U nexus nexus > nexus.sql`. Restore only to the NEXUS database after stopping the API and worker: `psql -U nexus -d nexus < nexus.sql`. Test restores in an isolated environment before relying on them.

Milestone 2B migrations are additive. The migration backfills an exact-ID resource key for existing Docker rows and adds logical-service, mapping, and dependency tables. There is no automatic down migration: back up before rollout and use a forward migration to correct mistakes. If reverting application code, leave the additive schema in place; do not drop the new tables or resource-key column without a reviewed restore/rollback procedure.

## Troubleshooting

- `docker compose -p nexus logs api worker` shows structured logs.
- `GET /healthz` checks process liveness; `GET /readyz` checks PostgreSQL.
- A failed check is only an observation. An incident opens after the service threshold and resolves on the next success.
