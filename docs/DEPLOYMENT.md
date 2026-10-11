# Deployment and operations

## Private deployment

From this repository, copy `.env.example` to `.env`, choose a unique database password, then run:

```sh
docker compose -p nexus up --build -d
```

Open `http://127.0.0.1:8780`. Do not change existing Compose projects, containers, volumes, or networks. This Compose file creates only `nexus_*` resources and does not publish PostgreSQL.

## Optional infrastructure collector

Host and Docker metrics require the separate `@nexus/collector` process to run on the monitored Ubuntu host. A host process is necessary to read host `/proc`, root filesystem capacity, uptime, network counters, and the local Docker Engine inventory; a containerized collector would report its own namespaces. The collector uses procfs/statfs for host metrics and only Docker container-list/inspect GET endpoints for inventory. Network metrics are cumulative non-loopback interface counters, not rates or guaranteed physical-link totals.

The collector is not started by Compose. It binds to `127.0.0.1:3010` by default and requires a `NEXUS_COLLECTOR_TOKEN`; the worker also requires that token when `NEXUS_COLLECTOR_URL` is set. Keep the token secret. The worker accepts HTTP only for loopback URLs and requires HTTPS for any remote collector; provide trusted certificates. Do not set a collector URL or change the bind address until the private route and firewall policy have been reviewed. Do not expose the collector publicly. Redirects are rejected, and requests have bounded timeouts. Without a configured collector, host/Docker monitoring remains unavailable while service health checks continue normally.

The default Docker socket grants root-equivalent access, even to a collector whose implementation only performs read-only requests. Prefer a host-side socket proxy restricted to `GET /containers/json` and `GET /containers/{id}/json`, granting the collector access only to that proxy socket. If direct socket access is unavoidable, use a dedicated local collector account and treat it as privileged; the service template grants only the configured socket group. Never add the Docker socket to NEXUS web/API containers.

`deploy/nexus-collector.service` is a template, not a ready-to-install unit. Replace its user, group, repository path, package-manager path, environment-file path, and socket-group placeholders using values discovered on the monitored host. Create a dedicated service account, provide an environment file with a unique token, and validate the unit before installation. Installing or starting it on a live Ubuntu host requires separate explicit approval. No host paths, IP addresses, container names, or credentials are assumed by the deployment instructions.

## Repository remote prerequisite

No Git remote is configured in the local repository. Configure and verify the intended GitHub remote before relying on remote CI or pushing these local commits; repository ownership, URL, branch, and access credentials must be supplied by the operator. Do not replace or force-push existing history.

## Backup and recovery

Back up with `docker compose -p nexus exec -T db pg_dump -U nexus nexus > nexus.sql`. Restore only to the NEXUS database after stopping the API and worker: `psql -U nexus -d nexus < nexus.sql`. Test restores in an isolated environment before relying on them.

## Troubleshooting

- `docker compose -p nexus logs api worker` shows structured logs.
- `GET /healthz` checks process liveness; `GET /readyz` checks PostgreSQL.
- A failed check is only an observation. An incident opens after the service threshold and resolves on the next success.
