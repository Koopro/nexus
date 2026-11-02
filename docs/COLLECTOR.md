# Host collector

The collector is a small read-only process that runs directly on the monitored Ubuntu host. A
container would see its own namespaces, not the host. It reports CPU, memory, root disk, uptime,
aggregate network counters, hostname, and Docker container inventory.

It exposes one authenticated endpoint on a Unix socket. It has no network access, no shell, and no
Docker action: the Docker client allows only the container list and inspect `GET` paths.

**Status:** tested against real Linux procfs in containers and a real Docker Engine in a disposable
Docker-in-Docker daemon. Never installed on the real host. See [VERIFICATION.md](VERIFICATION.md).

## How it connects

```
collector (host, systemd)  ->  /run/nexus-collector/collector.sock
worker (container)         ->  same path, bind-mounted read-only by compose.collector.yaml
```

A socket needs no TLS, no bridge-network bind, and no firewall rule. The worker still presents the
bearer token. `127.0.0.1` would not work here, because loopback inside the worker is the worker.

## Docker access decision

Decide this before installing, because it sets the host's risk.

| Option            | What you get                   | Risk                                                           |
| ----------------- | ------------------------------ | -------------------------------------------------------------- |
| Host metrics only | Host metrics; Docker `failing` | None beyond a local read-only process                          |
| `docker` group    | Host metrics and inventory     | Root-equivalent: anyone controlling this account owns the host |

The Docker socket has no read-only mode. The collector's allow-list limits what its code asks for,
not what a compromised process could do. For host metrics only, remove the `SupplementaryGroups`
line from the unit. The dashboard then shows Docker as failing with `DOCKER_UNAVAILABLE`, which is
accurate.

A filtering socket proxy would narrow this, but the collector speaks to a Unix socket and common
proxies listen on TCP, so one would need its own adapter and review.

## Prerequisites

Node.js 22 or newer at `/usr/bin/node` on the host, and the collector bundle, built from this
repository on any machine:

```sh
pnpm install --frozen-lockfile
pnpm bundle
ls dist/collector/nexus-collector.mjs
```

## Installation

Requires approval. Run on the monitored host:

```sh
sudo useradd --system --no-create-home --shell /usr/sbin/nologin nexus-collector
sudo install -d -m 755 /opt/nexus-collector
sudo install -m 644 nexus-collector.mjs /opt/nexus-collector/
sudo install -d -m 750 -o root -g nexus-collector /etc/nexus
TOKEN=$(openssl rand -hex 32)
sudo sh -c "umask 027; echo NEXUS_COLLECTOR_TOKEN=$TOKEN > /etc/nexus/collector.env"
sudo chgrp nexus-collector /etc/nexus/collector.env
sudo install -m 644 deploy/nexus-collector.service /etc/systemd/system/
sudo systemd-analyze verify /etc/systemd/system/nexus-collector.service
sudo systemctl daemon-reload
sudo systemctl enable --now nexus-collector
systemctl status nexus-collector --no-pager
```

Add the same token as `NEXUS_COLLECTOR_TOKEN` in NEXUS `.env`, then connect the worker:

```sh
docker compose -p nexus -f compose.yaml -f compose.collector.yaml up -d --wait
```

Use both `-f` flags on every later `up` so the worker keeps its socket mount.

## Verification

```sh
sudo curl --silent --unix-socket /run/nexus-collector/collector.sock http://collector/healthz
```

This prints `{"status":"ok"}`. Within a minute, **Settings** shows `Host collector` as `ok`, and
**Hosts & Docker** shows the host.

## Failure behavior

| Situation             | Result                                                                               |
| --------------------- | ------------------------------------------------------------------------------------ |
| Collector stopped     | Worker records `failing`; three failures open a warning incident; data turns stale   |
| Docker unavailable    | Host metrics continue; Docker reports `failing` separately                           |
| Collector restarts    | Socket is recreated in place. Directory mount survives, and the next poll reconnects |
| Clock ahead of worker | The sample is stamped with worker time, so it cannot look fresh forever              |

Without a reachable collector, a stale inventory neither opens nor resolves logical-service
incidents, because it proves nothing either way.

## Token rotation

Change the token in `/etc/nexus/collector.env` and `.env`, then:

```sh
sudo systemctl restart nexus-collector
docker compose -p nexus -f compose.yaml -f compose.collector.yaml up -d --wait
```

## Rollback

Return the worker to no collector, then stop the service:

```sh
docker compose -p nexus -f compose.yaml up -d --wait
sudo systemctl disable --now nexus-collector
```

## Removal

```sh
sudo systemctl disable --now nexus-collector
sudo rm /etc/systemd/system/nexus-collector.service
sudo systemctl daemon-reload
sudo rm -r /opt/nexus-collector /etc/nexus
sudo userdel nexus-collector
```

## Multiple hosts

Not supported. Resource keys have no host component, so a second collector would overwrite the first.
