# Troubleshooting

Start with **Settings**: it shows each monitoring component, its last success, and its last error.
Logs are structured JSON and never contain secrets:

```sh
docker compose -p nexus ps
docker compose -p nexus logs --tail 50 api worker migrate
```

## Startup

| Symptom                                   | Cause and fix                                                                       |
| ----------------------------------------- | ----------------------------------------------------------------------------------- |
| `Set POSTGRES_PASSWORD in .env`           | A required value is missing from `.env`                                             |
| `Invalid API configuration` or `worker`   | The log names each bad variable. Fix it and run `up` again                          |
| API `Exited (1)`, password authentication | Volume was created with a different `POSTGRES_PASSWORD`. Restore the original value |
| `migrate` failed, API never starts        | Intended. See `docker compose -p nexus logs migrate` and [RECOVERY.md](RECOVERY.md) |
| `up --wait` times out                     | `docker compose -p nexus ps -a` shows which service is unhealthy                    |
| Port `8780` in use                        | Another process holds it: `ss -ltnp 'sport = :8780'`                                |

## Dashboard

| Symptom                                    | Cause and fix                                                                         |
| ------------------------------------------ | ------------------------------------------------------------------------------------- |
| Overview reads `Unknown`                   | Read the reasons on the banner. An empty installation is `Unknown` by design          |
| Everything reads `stale`                   | The worker stopped. Check `docker compose -p nexus logs worker`                       |
| Sign-in returns "temporarily rate limited" | Ten failures in a minute block sign-in for five minutes. Restarting the API clears it |
| Signed out after a restart                 | Sessions live in API memory, so an API restart ends them                              |
| "Session has expired"                      | 12-hour limit reached. Sign in again                                                  |
| Cookies rejected on plain HTTP             | `NEXUS_COOKIE_SECURE=true` needs HTTPS. Use `false` on loopback                       |

## Monitoring

| Symptom                                       | Cause and fix                                                                                                    |
| --------------------------------------------- | ---------------------------------------------------------------------------------------------------------------- |
| Service shows `Destination blocked by policy` | Loopback, link-local, or a Docker-internal name. See [SECURITY.md](SECURITY.md#network-probes)                   |
| URL refused when saving                       | Same policy, also ports 22, 2375, 2376, 3000, 3001, 5432, 6443                                                   |
| HTTP target `degraded`                        | It answered with another status. Network targets use `HEAD`, which some devices reject with 405                  |
| Container reads `unknown`                     | It is running with no Docker healthcheck, so its health is genuinely unknown                                     |
| Logical service reads `unknown`               | No resource mapped, or a mapped container has no healthcheck                                                     |
| Logical service `degraded`, resource missing  | The mapped key is absent from current inventory. Containers outside Compose change ID when recreated; remap them |
| Backup job stays `unknown`                    | No report has arrived. See [BACKUP_REPORTING.md](BACKUP_REPORTING.md)                                            |
| Host metrics stale                            | See [COLLECTOR.md](COLLECTOR.md#failure-behavior)                                                                |
| `COLLECTOR_HTTP_401`                          | Tokens differ between `/etc/nexus/collector.env` and `.env`                                                      |
| Collector `TASK_FAILED`, socket not found     | Collector stopped, or `compose.collector.yaml` was left out of the last `up`                                     |
| `DOCKER_UNAVAILABLE`                          | Collector has no Docker group, or Docker is down                                                                 |

## Notifications

| Symptom                   | Cause and fix                                                                                     |
| ------------------------- | ------------------------------------------------------------------------------------------------- |
| All show `unconfigured`   | `NTFY_TOPIC` is empty. They send once it is set                                                   |
| `failed` after 5 attempts | Check server, token, and topic. Failed rows stay in history and are not resent automatically      |
| Burst of old alerts       | Events queued while ntfy was unconfigured send when it is configured                              |
| A duplicate arrives       | Delivery is at-least-once. A crash after ntfy accepts but before NEXUS records it causes a resend |

## Getting a clean view of the database

Read-only, from the host:

```sh
docker compose -p nexus exec db psql -U nexus -d nexus \
  -c "SELECT state, count(*) FROM backup_notification_outbox GROUP BY state" \
  -c "SELECT component, status, consecutive_failures, last_success_at FROM component_status"
```
