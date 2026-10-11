# Deployment and operations

## Private deployment

From this repository, copy `.env.example` to `.env`, choose a unique database password, then run:

```sh
docker compose -p nexus up --build -d
```

Open `http://127.0.0.1:8780`. Do not change existing Compose projects, containers, volumes, or networks. This Compose file creates only `nexus_*` resources and does not publish PostgreSQL.

## Backup and recovery

Back up with `docker compose -p nexus exec -T db pg_dump -U nexus nexus > nexus.sql`. Restore only to the NEXUS database after stopping the API and worker: `psql -U nexus -d nexus < nexus.sql`. Test restores in an isolated environment before relying on them.

## Troubleshooting

- `docker compose -p nexus logs api worker` shows structured logs.
- `GET /healthz` checks process liveness; `GET /readyz` checks PostgreSQL.
- A failed check is only an observation. An incident opens after the service threshold and resolves on the next success.
