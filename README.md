# NEXUS

Self-hosted operations platform for a homelab. One dashboard for host and Docker state, service health,
configured dependencies, network reachability, backup results, incidents, and notifications.

NEXUS observes. It does not manage containers, run backups, or change network devices.

**Status: 1.0.0-rc.1.** Software-complete and verified on disposable infrastructure. Not yet deployed
to real infrastructure. See [what has been verified](docs/VERIFICATION.md) and
[release notes](CHANGELOG.md).

## Features

- **Overview**: an honest overall state. Unknown or stale data never counts as healthy.
- **Incidents**: one ledger across all modules, with severity, acknowledgement, resolution, history,
  delivery state, and configured dependents.
- **Services**: HTTP health checks with destination policy.
- **Topology**: logical services, Docker resource mappings, and directed dependencies.
- **Hosts & Docker**: read-only metrics and inventory from an optional host collector.
- **Network**: explicit DNS, TCP, and HTTP(S) checks with thresholds.
- **Backups**: failure, overdue, and stale detection from reports your workflows send.
- **Notifications**: durable ntfy delivery with retry and history.
- **Self-monitoring**: every worker task reports its own health.

Not implemented: ICMP, SNMP, packet loss, throughput, vendor telemetry, automatic dependency discovery,
multiple hosts, multiple users.

## Quick start

Read the [deployment guide](docs/DEPLOYMENT.md) first if this host runs anything else.

```sh
cp .env.example .env
chmod 600 .env
# Set POSTGRES_PASSWORD and NEXUS_ADMIN_PASSWORD, for example with: openssl rand -hex 32
docker compose -p nexus up --build -d --wait
```

Open `http://127.0.0.1:8780`. Only the dashboard is published, and only on loopback.

## Documentation

| Guide                                              | Contents                                          |
| -------------------------------------------------- | ------------------------------------------------- |
| [Deployment](docs/DEPLOYMENT.md)                   | Install, configure, upgrade, roll back, uninstall |
| [Collector](docs/COLLECTOR.md)                     | Host and Docker monitoring                        |
| [Backup reporting](docs/BACKUP_REPORTING.md)       | Connecting backup workflows                       |
| [Recovery](docs/RECOVERY.md)                       | Backup, restore, failure procedures, retention    |
| [Troubleshooting](docs/TROUBLESHOOTING.md)         | Symptoms and fixes                                |
| [Architecture](docs/ARCHITECTURE.md)               | How it works                                      |
| [Security](docs/SECURITY.md)                       | Boundaries, policies, residual risks              |
| [Verification](docs/VERIFICATION.md)               | What was tested, how, and what was not            |
| [Project plan](docs/PROJECT_PLAN.md)               | Decisions and next steps                          |
| [Completion plan](docs/PROJECT_COMPLETION_PLAN.md) | Audit findings and priorities                     |

## Development

Node.js 22 and pnpm 11.

```sh
pnpm install
pnpm format:check && pnpm lint && pnpm typecheck && pnpm build
pnpm test            # database suites skip without NEXUS_TEST_DATABASE_URL
pnpm test:e2e        # browser tests with mocked API responses, against the build
pnpm test:stack      # production images, real API, worker, PostgreSQL. Needs Docker
```

Test commands are in [VERIFICATION.md](docs/VERIFICATION.md).
