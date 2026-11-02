# Deployment guide

Everything below is run by the operator on the Ubuntu Docker host. Nothing here has been run
against the live homelab. Commands that change the host are approval-gated: see
[Approval gates](#approval-gates).

Related guides: [collector](COLLECTOR.md), [backup reporting](BACKUP_REPORTING.md),
[recovery](RECOVERY.md), [troubleshooting](TROUBLESHOOTING.md).

## 1. Prerequisites

- Ubuntu host with Docker Engine and the Compose plugin (Compose v2.24 or newer).
- Free loopback port `8780`, and no existing Compose project named `nexus`.
- Git checkout of this repository at the release you intend to run.

Check for conflicts first. These commands only read:

```sh
docker compose ls --all
docker volume ls --filter name=nexus
docker network ls --filter name=nexus
ss -ltn 'sport = :8780'
```

If `nexus` resources already exist, stop and decide what they are. Do not assume they are disposable.
To install beside them, set a unique `NEXUS_NETWORK_NAME` and `NEXUS_POSTGRES_VOLUME` and use a
different project name with `-p`.

## 2. Configuration

```sh
cp .env.example .env
chmod 600 .env
```

| Variable                               | Required | Purpose                                                                    |
| -------------------------------------- | -------- | -------------------------------------------------------------------------- |
| `POSTGRES_PASSWORD`                    | Yes      | Database password. Must be URL-safe because it is placed in a URL.         |
| `NEXUS_ADMIN_PASSWORD`                 | Yes      | Dashboard password, at least 32 bytes.                                     |
| `NEXUS_COOKIE_SECURE`                  | No       | Set `true` only when the browser reaches NEXUS over HTTPS.                 |
| `NEXUS_BACKUP_REPORT_TOKEN`            | No       | Enables backup reporting. At least 32 bytes.                               |
| `NEXUS_COLLECTOR_TOKEN`                | No       | Shared with the host collector. At least 32 bytes.                         |
| `NTFY_TOPIC`, `NTFY_BASE_URL`          | No       | Enables notifications. Keep the topic private.                             |
| `NTFY_TOKEN`                           | No       | ntfy bearer token. Use HTTPS when set.                                     |
| `NTFY_PRIORITY`, `NTFY_TIMEOUT_MS`     | No       | Default priority 1-5; timeout 500-30000 ms.                                |
| `CHECK_INTERVAL_MS`                    | No       | Worker task interval, 5000-86400000. Default 60000.                        |
| `NEXUS_INFRASTRUCTURE_MAX_AGE_SECONDS` | No       | Age after which host and Docker data count as stale. Default 180.          |
| `NEXUS_RETENTION_*_DAYS`               | No       | History retention. See [RECOVERY.md](RECOVERY.md#retention). `0` disables. |

The API and worker validate configuration at startup and exit naming the invalid variable, never
its value.

## 3. Secret generation

```sh
for name in POSTGRES_PASSWORD NEXUS_ADMIN_PASSWORD; do
  sed -i "s|^$name=.*|$name=$(openssl rand -hex 32)|" .env
done
```

Hex output is URL-safe. Store a copy of `.env` in your password manager: database backups do not
contain it, and a restore needs it.

## 4. Initial database setup and migrations

There is no manual step. PostgreSQL initializes its volume on first start. The one-shot `migrate`
service applies pending migrations on every `up`, and the API and worker wait for it to succeed.

To inspect what a release will apply before starting it, read `packages/database/drizzle/`.
Migrations only move forward. There is no down migration, so take a backup before any upgrade.

## 5. Starting NEXUS

```sh
docker compose -p nexus up --build -d --wait
docker compose -p nexus ps
```

`--wait` returns once services are healthy, or fails if they are not. This command creates or
recreates containers in the `nexus` project only.

## 6. Administrator sign-in

Open `http://127.0.0.1:8780`. From another machine, use an SSH tunnel:

```sh
ssh -L 8780:127.0.0.1:8780 user@ubuntu-host
```

Sessions last 12 hours and end when the API restarts. Rotating `NEXUS_ADMIN_PASSWORD` needs a
restart of the API, which also ends all sessions.

## 7. Health verification

```sh
docker compose -p nexus ps
docker compose -p nexus exec api node -e \
  "fetch('http://localhost:3001/readyz').then(async r=>console.log(r.status, await r.text()))"
docker compose -p nexus logs --tail 20 worker
```

Then in the dashboard:

- **Settings**: `Monitoring worker` is `ok` and its last success is under a minute old.
- **Overview**: an empty installation reads `Unknown`, with "No monitoring is configured". That is
  correct. NEXUS reports `Operational` only when something is monitored and every result is current.

## 8. First configuration

- **Services**: add HTTP checks. Loopback, link-local, Docker-internal names, and ports 22, 2375,
  2376, 3000, 3001, 5432, and 6443 are refused.
- **Topology**: add logical services and their configured dependencies.
- **Network**: add DNS, TCP, or HTTP(S) targets, one host at a time.
- **Backups**: add jobs, then connect reporters.

## 9. Host collector

Optional. Follow [COLLECTOR.md](COLLECTOR.md). Without it, host and Docker pages read "Not configured"
while everything else keeps working.

## 10. Backup reporter

Optional. Follow [BACKUP_REPORTING.md](BACKUP_REPORTING.md).

## 11. ntfy

Set in `.env`, then apply with `docker compose -p nexus up -d --wait`:

```sh
NTFY_BASE_URL=https://ntfy.example.org
NTFY_TOPIC=<private topic>
NTFY_TOKEN=<token, if the server requires one>
```

The worker validates these at startup. Delivery uses JSON publishing. Priorities come from each event:
service and backup failures use 5, network and overdue 4, recoveries 3. `NTFY_PRIORITY` applies only
to events with no priority of their own. Each message gets up to five attempts with backoff. History
is on the **Notifications** page.

Queued events are held while ntfy is unconfigured and sent when it is configured, so the first
delivery after setup may include older events.

## 12. Upgrades

```sh
git fetch
git log --oneline HEAD..<release-tag>          # review what changes
ls packages/database/drizzle/                  # review new migrations
# Back up first: see RECOVERY.md
git checkout <release-tag>
docker compose -p nexus up --build -d --wait
```

## 13. Rollback

Application code can roll back only while the schema is compatible. If a release added migrations,
restore the pre-upgrade backup: older code does not know the new schema, and there are no down
migrations.

```sh
docker compose -p nexus stop api worker web
git checkout <previous-tag>
# If the failed release applied migrations, restore the pre-upgrade backup now: see RECOVERY.md
docker compose -p nexus up --build -d --wait
```

## 14. Database backup

```sh
docker compose -p nexus exec -T db pg_dump -U nexus -d nexus --format=custom \
  > nexus-$(date -u +%Y%m%dT%H%M%SZ).dump
```

## 15. Database restoration

See [RECOVERY.md](RECOVERY.md#restore). The procedure was verified on disposable databases.

## 16. Troubleshooting

See [TROUBLESHOOTING.md](TROUBLESHOOTING.md).

## 17. Uninstallation

Removes containers and networks of the `nexus` project and keeps data:

```sh
docker compose -p nexus down
```

Deleting the volume is permanent. Take a backup, confirm the name, and run this only when you mean it:

```sh
docker volume inspect nexus_postgres
docker volume rm nexus_postgres
```

The collector has its own [removal steps](COLLECTOR.md#removal).

## External access

NEXUS stays on loopback. Do not publish it to enable remote access. The design below is a proposal
for a future separate review, not an instruction.

Cloudflare Tunnel to `http://127.0.0.1:8780`, behind Cloudflare Access with an MFA policy limited
to named identities, would need:

1. A security review of this document and [SECURITY.md](SECURITY.md).
2. `NEXUS_COOKIE_SECURE=true`.
3. Access in front of every path, including `/api/`. Backup reporting from outside would need a
   service token or a separate private route.
4. A decision on login throttling: behind a proxy, all clients share one observed address, so ten
   wrong passwords block sign-in for everyone for five minutes.

## Approval gates

Each of these changes something outside this repository and needs explicit operator approval:

| Action                              | Why it is gated                                      |
| ----------------------------------- | ---------------------------------------------------- |
| Running NEXUS on the homelab host   | Production deployment; applies production migrations |
| Installing the collector            | Adds a host service                                  |
| Adding the collector to `docker`    | Root-equivalent access to the Docker daemon          |
| Configuring a real ntfy topic       | Sends real notifications                             |
| Pointing a backup workflow at NEXUS | Changes a real backup workflow                       |
| Cloudflare Tunnel or Access         | Public exposure                                      |
| Adding a Git remote and pushing     | Needs an account and repository decision             |
