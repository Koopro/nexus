# Recovery guide

## What a backup contains

A database dump holds configuration and history: services, topology, targets, jobs, incidents, and
observations. It does not hold secrets. Keep `.env` and the source revision in your password manager.
A dump can contain URLs entered before credential rejection existed, so protect it like a credential
file.

## Backup

```sh
docker compose -p nexus exec -T db pg_dump -U nexus -d nexus --format=custom \
  > nexus-$(date -u +%Y%m%dT%H%M%SZ).dump
```

Keep at least one copy off the host. NEXUS does not back itself up.

## Test a backup without touching production

Restores into a separate throwaway container with no published port:

```sh
docker run -d --rm --name nexus-restore-check -e POSTGRES_PASSWORD=check postgres:17-alpine
until docker exec nexus-restore-check pg_isready -h 127.0.0.1 -U postgres; do sleep 1; done
docker exec nexus-restore-check createdb -U postgres nexus
docker exec -i nexus-restore-check pg_restore -U postgres -d nexus --no-owner --no-privileges \
  < nexus-<timestamp>.dump
docker exec nexus-restore-check psql -U postgres -d nexus \
  -c 'SELECT count(*) FROM drizzle.__drizzle_migrations' \
  -c 'SELECT count(*) FROM services'
docker stop nexus-restore-check
```

`--rm` removes that container and its data when stopped.

## Restore

This replaces production data and needs explicit approval. Take a fresh dump of the current state
first, even if it looks broken.

```sh
docker compose -p nexus stop api worker web
docker compose -p nexus exec -T db pg_dump -U nexus -d nexus --format=custom > before-restore.dump
docker compose -p nexus exec -T db dropdb -U nexus --force nexus
docker compose -p nexus exec -T db createdb -U nexus nexus
docker compose -p nexus exec -T db pg_restore -U nexus -d nexus --no-owner --no-privileges \
  < nexus-<timestamp>.dump
git checkout <revision matching the backup>
docker compose -p nexus up --build -d --wait
```

The `migrate` job brings an older dump up to the current schema. Then open **Settings** and confirm
the worker is `ok`. Dropping the database while connected tools are stopped is why `api`, `worker`,
and `web` stop first.

## Failure procedures

| Failure                     | Procedure                                                                                                             |
| --------------------------- | --------------------------------------------------------------------------------------------------------------------- |
| Database container down     | `docker compose -p nexus logs db`. Check disk space with `df -h`. API `/readyz` fails until it returns, then recovers |
| Database volume lost        | Recreate the stack and restore the latest dump. History since the dump is lost                                        |
| Disk full                   | Free space without touching other projects. Lower retention days. Then restart `db`                                   |
| `migrate` job failed        | `docker compose -p nexus logs migrate`. API and worker stay stopped by design. Restore the pre-upgrade dump if needed |
| Worker crash or restart     | Automatic. Claims on in-flight network checks expire, and outbox rows retry                                           |
| Worker down                 | Overview turns `Unknown` within two minutes. No notification can be sent while it is down                             |
| ntfy outage                 | Monitoring continues. Each message retries up to five times, then shows `failed`                                      |
| Lost administrator password | Set a new `NEXUS_ADMIN_PASSWORD` in `.env`, then `docker compose -p nexus up -d --wait`                               |
| Suspected secret exposure   | Rotate all values in `.env` and the collector and reporter tokens. Dumps may hold older URLs                          |

## Retention

The worker prunes history hourly, in bounded batches, so a backlog cannot hold long locks.

| Variable                              | Default | Removes                                        |
| ------------------------------------- | ------- | ---------------------------------------------- |
| `NEXUS_RETENTION_OBSERVATION_DAYS`    | 30      | Health and network observations, host samples  |
| `NEXUS_RETENTION_INCIDENT_DAYS`       | 365     | Resolved incidents                             |
| `NEXUS_RETENTION_NOTIFICATION_DAYS`   | 90      | Sent and failed notifications                  |
| `NEXUS_RETENTION_BACKUP_HISTORY_DAYS` | 365     | Backup attempts, report IDs, condition history |

`0` keeps that history indefinitely. Open incidents, undelivered notifications, the newest host
sample, and each job's newest attempt are never removed. Audit records are not pruned.

A report retried after `NEXUS_RETENTION_BACKUP_HISTORY_DAYS` is treated as new, because its event ID
is gone.
