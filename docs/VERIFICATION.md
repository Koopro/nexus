# Verification

What has been tested, how, and what has not. Recorded for release `1.0.0-rc.1` on Windows 11 with
Docker Desktop 29, Node.js 22.14, and PostgreSQL 17.

## Evidence levels

| Level      | Meaning                                                                    |
| ---------- | -------------------------------------------------------------------------- |
| Local      | Run in this repository with no external system                             |
| Disposable | Run against throwaway PostgreSQL, containers, or a throwaway Docker Engine |
| Mocked     | The external system was simulated, so real behavior is unproven            |
| Live       | Run against real homelab infrastructure                                    |

**Nothing in this release has reached the Live level.**

## Results

| Check                                       | Level      | Result                                      |
| ------------------------------------------- | ---------- | ------------------------------------------- |
| Prettier, lint, type check                  | Local      | Pass                                        |
| Unit and integration tests                  | Disposable | 152 passed, 1 skipped                       |
| Production build and bundles                | Local      | Pass                                        |
| Browser tests with mocked API               | Mocked     | 13 passed                                   |
| Real-stack browser journeys                 | Disposable | 9 passed                                    |
| Deployment boundaries on running containers | Disposable | Pass                                        |
| Graceful shutdown under SIGTERM             | Disposable | API and worker exit 0, worker drains        |
| Upgrade from 0005 through 0007 with data    | Disposable | 20 relationships and 12 indexes preserved   |
| Backup and restore verifier                 | Disposable | 18 tables, relationships, constraints       |
| Documented restore commands                 | Disposable | Deleted row recovered, API ready            |
| Collector against a real Docker Engine      | Disposable | 10 of 10 checks, Docker 27.5 in Docker      |
| Collector unit                              | Disposable | `systemd-analyze` passes, exposure 2.6 "OK" |
| Scale check                                 | Disposable | All within budget                           |
| `pnpm audit --prod`                         | Local      | No known vulnerabilities                    |

The skipped test exercises a real Unix socket and does not run on Windows. The real-stack journeys cover
the same path on Linux.

### Test counts

| Package                | Passed |
| ---------------------- | ------ |
| `@nexus/contracts`     | 16     |
| `@nexus/integrations`  | 7      |
| `@nexus/collector`     | 5      |
| `@nexus/database`      | 56     |
| `@nexus/api`           | 30     |
| `@nexus/worker`        | 38     |
| `@nexus/web` component | 0      |

`@nexus/web` has no component tests. The browser suites cover it.

### Real-stack journeys

`pnpm test:stack` builds the production images and runs them with real PostgreSQL. A fixture container
replaces every external system. Covered: sign-in rejection and success, security headers, unauthenticated
refusal, overview, real procfs metrics, Docker inventory over the collector's Unix socket, service failure,
incident, acknowledgement, ntfy delivery with non-Latin-1 titles, recovery, notification history, resource
mapping, dependency cycle refusal, container failure raising a service incident with dependents, network
targets, policy refusal, the backup reporter script with idempotent retry, sign-out, and session revocation.

Session expiry after 12 hours is tested with a fake clock at API level, and its browser behavior with a
mocked 401.

### Deployment boundaries

Checked on running containers by `scripts/stack-e2e.mjs`: `api`, `worker`, and `web` run as `node`, with
read-only root filesystems, not privileged, and no Docker socket mount. PostgreSQL publishes no port. CI
repeats the socket, database port, and loopback checks statically. The `127.0.0.1:8780` binding is checked
statically because the test stack uses a random port.

### Scale

`pnpm verify:scale` on a disposable database, with 200 services, 250 network targets, 100 backup jobs with a
year of attempts, 2,000,000 observations, 50,000 incidents, and 100,000 notifications. Worst of five runs:

| Query                   | Time   | Budget  |
| ----------------------- | ------ | ------- |
| Operations overview     | 220 ms | 1000 ms |
| Topology                | 17 ms  | 500 ms  |
| Network overview        | 173 ms | 500 ms  |
| Backup overview         | 321 ms | 500 ms  |
| Open incidents          | 140 ms | 500 ms  |
| Resolved incidents page | 150 ms | 500 ms  |
| Notification history    | 35 ms  | 500 ms  |
| Claim notifications     | 117 ms | 500 ms  |

An earlier run measured the overview at 806 ms on the same data, so timings on this development machine
vary. A retention pass removed its 100,000-row limit in 1.4 seconds, and later passes continue the backlog.
No index or query change was needed beyond those in migration 0007.

## Milestone 3A.1 gap

The earlier report that upgrade, restore, and authentication verification had not run was accurate at
audit time. All three have now run. The historical sensitive-data scan queried URLs and observation errors
on the disposable upgrade database and found none, which shows the query works and says nothing about a
real database. No real NEXUS database was available to assess. For a database upgraded from before 1.0, review
`services.url`, `logical_services.endpoint`, and `health_observations.error_message` for credentials,
and rotate anything found.

## Known test weakness

One real-stack run out of the last six failed in the journey where a stopped container raises a service
incident: the incident did not appear within 60 seconds. It did not reproduce in the two runs after it. The
cause is unconfirmed. That run followed a heavy scale check, and each poll allowed only 2 seconds for a page
reload, which is now 5 seconds. The journey now prints topology, incident, and component state on failure.
Treat a recurrence as a possible product bug, not as test noise.

## Not verified

| Item                                  | Why                   | What remains                         |
| ------------------------------------- | --------------------- | ------------------------------------ |
| Deployment on the Ubuntu host         | Needs approval        | [Deployment guide](DEPLOYMENT.md)    |
| Collector running under real systemd  | Needs approval        | Unit syntax checked, service not run |
| The real host's Docker daemon         | Needs approval        | Disposable engine tested instead     |
| Real ntfy server                      | Needs topic, approval | Mock server only                     |
| Real backup workflow                  | Needs approval        | Reporter tested against real API     |
| Starlink Mini, TL-SG108E, Cudy AP3600 | No verified interface | Generic probes only                  |
| GitHub Actions                        | No remote exists      | Workflow has never run               |
| Linux host running the test suite     | Developed on Windows  | Containers are Linux; tests were not |
| Browser support beyond Chromium       | Not tested            |                                      |
| Formal accessibility audit            | Not performed         | Labels, focus, keyboard use reviewed |

## Running the checks

```sh
pnpm format:check && pnpm lint && pnpm typecheck && pnpm build
pnpm test
pnpm test:e2e
pnpm test:stack
pnpm verify:collector
pnpm audit --prod
```

Database suites need a disposable PostgreSQL with migrations applied. Tests refuse any URL that is not
loopback and named `nexus_*_test*`. Never point them at a database you care about.

```sh
docker run -d --rm --name nexus-test-db -e POSTGRES_USER=nexus_test -e POSTGRES_PASSWORD=test \
  -e POSTGRES_DB=nexus_local_test --tmpfs /var/lib/postgresql/data -p 127.0.0.1:55432:5432 postgres:17-alpine
export NEXUS_TEST_DATABASE_URL=postgresql://nexus_test:test@127.0.0.1:55432/nexus_local_test
export DATABASE_URL=$NEXUS_TEST_DATABASE_URL
export NEXUS_REQUIRE_DATABASE_TESTS=true
pnpm db:migrate && pnpm test
```

Use a separate database for `pnpm verify:scale`. It leaves its rows behind, and those rows break the
integration suites.

The upgrade check `pnpm --filter @nexus/database verify:m3a1-upgrade` and
`scripts/verify-db-restore.ps1` run inside `compose.m3a1-verification.yaml`. Each refuses anything but its
named disposable databases.
