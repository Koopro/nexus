# Nexus

A fast, self-hosted control panel for your home servers. See live stats, control Docker containers,
read their logs, open consoles inside them, and open a shell on the machine, all from the browser.
One installation controls several machines on your network: your server, a Raspberry Pi, and later
your NAS or media server.

- **Agent** (`agent/`): one small Rust binary per machine. Collects stats, talks to Docker, runs
  consoles. Built with axum, tokio, bollard and sysinfo.
- **Panel** (`panel/`): a Nuxt 4 + Nuxt UI single-page app, served by the hub.

![Node dashboard](docs/screenshots/node.png)

## How it fits together

```
Browser ──► Hub (nexus, panel enabled) ──► local agent API
                        │
                        ├──► Raspberry Pi (nexus, agent only)
                        └──► NAS          (nexus, agent only)
```

Every machine runs the same `nexus` binary. On the hub, `panel.enabled = true` serves the web UI,
handles sign-in, and forwards requests to the other nodes with each node's token. Node tokens stay
on the hub and never reach the browser. Live data (logs, consoles, shells) flows over WebSockets,
proxied the same way.

## Features

| | |
| --- | --- |
| Overview | All nodes at a glance: online state, CPU, memory, disk, running containers |
| Node dashboard | Live CPU, memory and network charts (10 min history), per-core load, disks, interfaces, temperatures, uptime, load |
| Containers | List with filter, start, stop, restart; per-container CPU, memory and network; create, edit (recreate with rollback), duplicate, rename, remove, update to a newer image |
| Stacks | Docker Compose stacks: write or paste a compose file and `.env`, deploy, pull and redeploy, start, stop, take down; take over stacks started by Portainer or by hand ([docs/docker.md](docs/docker.md)) |
| Updates | Automatic container updates on a schedule like Watchtower, per container or stack, with rollback when the new version doesn't stay up and notifications ([docs/updates.md](docs/updates.md)) |
| Images, volumes, networks | Pull, remove and prune images; check registries for newer images and update the containers on them; create and remove volumes and networks (bridge, macvlan, ipvlan), connect containers; disk usage and cleanup; private registry logins |
| Backups | Scheduled backups of volumes, stacks, folders and the Nexus settings to a folder, SMB/NFS share or SFTP server; retention, restore, alerts when a run fails ([docs/backups.md](docs/backups.md)) |
| Logs | Live log stream (last 500 lines, then follows) |
| Console | Interactive terminal inside a container (bash, or sh), with custom command and user |
| Host terminal | Shell on the machine itself (off by default) |
| Power | Reboot and shut down, with confirmation (off by default) |
| Nodes | Add a Pi or NAS by address and token; the hub tests the connection before saving |
| Network map | Finds every device on the LAN (router, switches, access points, NAS, PCs, phones, TVs, smart home) and draws the network as an interactive map; managed switches show which port each device is on; new and offline devices stand out |
| Dashboard | A start page you arrange yourself: app tiles with icons and a status light, bookmarks, machine and container widgets, clock, web search and notes; drag to reorder, choose sizes, add apps straight from running containers |
| Nexus updates | The hub spots a new Nexus release; one button updates every linked machine and then the hub, each checking the release's signature first, with automatic rollback ([docs/updating.md](docs/updating.md)) |
| Personalize | English or German, light or dark, accent color, gray tone, corners and start page |

## Lightweight

Nexus does the jobs of Portainer, Uptime Kuma and Homarr (plus backups and automatic updates) in
one process and needs less memory than any one of them. Measured on x86_64 Linux on 2026-12-17 (fresh installs, nothing configured):

| | Download | On disk | Memory, idle |
| --- | --- | --- | --- |
| **Nexus 2.0.0-alpha.3**, native | **8.7 MB** | **19 MB** (14.6 MB binary + panel) | **12–14 MB** |
| **Nexus 2.0.0-alpha.3**, Docker image | **33 MB** | **105 MB** (34 MB of it is Docker Compose) | **12 MB** |
| Portainer CE (latest) | 46 MB | 202 MB | 17 MB (before first sign-in) |
| Uptime Kuma 2 | 619 MB | 2.5 GB | 108 MB (no monitors) |
| Homarr 1.x | 219 MB | not measured | not measured |
| The three together | 884 MB | 2.7 GB + Homarr | 125 MB + Homarr |

The panel's first load is 240 KB (brotli), every other page loads on demand. The hub uses no
database server, no Node and no Python at runtime.

To keep it that way, CI fails when the binary, the panel or the hub's idle memory grows past
[scripts/size-budget.env](scripts/size-budget.env). Check locally after a build with
`scripts/size-check.sh --rss`.

## Install

Nexus runs on every machine you want to see. One of them, the **hub**, also serves the web
panel; put it on something that is always on (home server, NAS, Pi). Every other machine runs it
as an **agent** without the panel. Your desktop needs nothing: you just open the panel.
Linux with systemd on amd64, arm64 (Pi 3/4/5 with 64-bit OS) or armv7 (32-bit Pi OS). Release
builds are static, so they run on any distribution.

### The hub

From a release:

```sh
curl -fsSL https://github.com/Koopro/nexus/releases/latest/download/install.sh | sudo sh -s hub
```

Or from a source checkout, after [building](#build): `sudo ./scripts/install.sh hub`.

It prints the panel address and a one-time **setup code**. Open the address, enter the code and
create the first admin account. Add more people with their own role under Users (see
[docs/users.md](docs/users.md)). The setup guide then walks you through adding machines, the network
map and a security check. (Show the code again with `sudo nexusctl setup-code`; it is also in the
log. Ten wrong codes lock setup until Nexus restarts. A `panel.password_hash` in nexus.toml skips
browser setup and becomes the account `admin`.)

### Other machines

The panel's **Add a machine** gives you one command with a token it made, so nothing has to be
copied back:

```sh
curl -fsSL http://HUB:8790/install.sh | sudo NEXUS_FROM=http://HUB:8790 NEXUS_AGENT_TOKEN=... sh -s agent
```

The machine downloads Nexus **from your hub**, so it needs no internet and no GitHub. The hub
hands out the installer (`/install.sh`) and its builds (`/dist/`) without a login (`allow_from`
still applies). A hub installed from a release has builds for every CPU type. A hub installed from
a checkout has its own type, plus anything you packed into `dist/` with `scripts/package.sh`; for
other types it hands out the source and the machine builds Nexus itself (10 to 30 minutes on a Pi,
Rust is installed to `/var/cache/nexus`).

### Managing an installation

The installer stays on the machine as `nexusctl`:

```sh
sudo nexusctl update             # newest version from where it was installed (hub or release)
sudo nexusctl status             # version, role, service state, address
sudo nexusctl setup-code         # the hub's one-time setup code
sudo nexusctl logs               # follow the log
sudo nexusctl uninstall          # remove Nexus, keep /etc/nexus and /var/lib/nexus
sudo nexusctl uninstall --purge  # remove everything
```

Easier: **Nexus updates** in the panel updates the hub and every linked machine with one button
([docs/updating.md](docs/updating.md)). By hand: update the hub first, then `nexusctl update` on
each agent fetches the hub's new build.

The installer puts the binary in `/usr/local/bin/nexus`, the panel in `/usr/share/nexus`, writes
`/etc/nexus/nexus.toml` (mode 600, via `nexus init`) only if there is none, and runs the `nexus`
systemd service on port 8790. Downloads are checked against `SHA256SUMS`.

### Docker

```sh
docker compose up -d
docker compose logs nexus   # shows the setup code
```

No preparation: the first start writes `nexus.toml` into the `nexus-data` volume (mount your own
at `/etc/nexus/nexus.toml` to manage it yourself). The image comes from
`ghcr.io/koopro/nexus`; until one is published, use `docker compose up -d --build`. Set
`NEXUS_ROLE: agent` (and `NEXUS_AGENT_TOKEN`) to run an agent instead. A native install gives
the most accurate disk stats.

## Build

You need Rust (stable) and Node.js 22 with pnpm.

```sh
cd agent && cargo build --release            # -> agent/target/release/nexus
cd ../panel && pnpm install && pnpm build     # -> panel/.output/public
```

Static builds for other machines, as the releases have them, with
[cargo-zigbuild](https://github.com/rust-cross/cargo-zigbuild) (`pip install ziglang cargo-zigbuild`):

```sh
rustup target add aarch64-unknown-linux-musl
cd agent && cargo zigbuild --release --target aarch64-unknown-linux-musl
cd .. && ./scripts/package.sh agent/target/aarch64-unknown-linux-musl/release/nexus arm64
# -> dist/nexus-linux-arm64.tar.gz; reinstall the hub from the checkout to hand it out
```

Targets: `x86_64-unknown-linux-musl` (amd64), `aarch64-unknown-linux-musl` (arm64),
`armv7-unknown-linux-musleabihf` (armv7).

### Releases

Pushing a tag such as `v2.0.0-alpha.3` to GitHub runs `.github/workflows/release.yml`: static
builds for all three CPU types, the source archive, `SHA256SUMS`, `install.sh` and a multi-arch
image on ghcr.io. `SHA256SUMS` is signed with minisign so machines can update themselves safely;
set up the signing key once as described in [docs/updating.md](docs/updating.md). The one-line hub install needs those release files to be downloadable without a
login, so the repository (or at least its releases) must be public.

## Configuration

See [`deploy/nexus.example.toml`](deploy/nexus.example.toml). Useful commands:

```sh
nexus gen-token            # new agent token
nexus hash-password        # reads a password on stdin, prints the hash for panel.password_hash
nexus reset-password anna  # locked out: new password from stdin, 2FA off (restart after)
nexus --config ./nexus.toml serve
```

Features that can change the machine are opt-in per node:

```toml
[features]
docker = true          # containers: list, start, stop, restart, logs
container_exec = true  # consoles inside containers
host_shell = false     # shell on the host
power = false          # reboot / shutdown
homeassistant = true   # Home Assistant: status, updates, backups, logs (see docs/homeassistant.md)
```

## Development

```sh
# Terminal 1: a hub on 127.0.0.1:8790 (create a dev config with the commands above)
cd agent && cargo run -- --config ./nexus.dev.toml

# Terminal 2: the panel with hot reload, proxying /api to the hub
cd panel && pnpm dev
```

### Every feature

Each feature ships with notes under `## Unreleased` in CHANGELOG.md, an updated README, and a new
version from `scripts/bump-version.sh` (sets Cargo.toml, Cargo.lock and package.json, and turns
the notes into the version's section). `scripts/check-release.sh` and CI fail a `feat` commit
that skips one of them, and `scripts/size-check.sh` fails one that makes Nexus too big. The
working rules are in [CLAUDE.md](CLAUDE.md).

`cargo test`, `cargo clippy`, and `pnpm typecheck` run in CI.

### Network discovery

Every node can map the LAN it sits on (Network page, pick the machine at the top). A scan of a /24
takes about 4 seconds and runs every 15 minutes, or on demand:

- **Who is there:** a UDP nudge to every address fills the kernel's ARP table, TCP connects to a
  few common ports catch the rest. No root, no raw sockets, no nmap.
- **What it is:** MAC vendor, open ports, mDNS/Bonjour services, reverse DNS, NetBIOS names and
  SNMP `sysDescr` decide between router, switch, access point, NAS, server, PC, phone, printer,
  TV, smart home device and camera. Machines running Nexus are marked and can be added in one click.
- **How it is wired:** managed switches that answer SNMP v2c report their forwarding tables
  (BRIDGE-MIB / Q-BRIDGE-MIB) and LLDP neighbours, so the map shows which switch port each device
  is plugged into. Unmanaged switches are invisible to any scan; devices behind them are drawn
  under the router with a dashed line.

Devices that disappear stay on the map as offline for 30 days. In Docker, discovery needs
`network_mode: host` (already set in `compose.yaml`).

## Security

Nexus can run commands on your machines, so treat it like SSH:

- Keep it on your LAN or behind a VPN such as Tailscale or WireGuard. Do not port-forward it.
- Agent-to-agent traffic is plain HTTP on your LAN by default. Put an HTTPS reverse proxy in front
  if the network is not trusted, and set `secure_cookies = true` on the hub (it is also set
  automatically when the proxy sends `X-Forwarded-Proto: https`). The proxy must pass the
  original `Host` header through (Caddy does by default; nginx needs `proxy_set_header Host $host`).
- On agents, set `allow_from` to the hub's address so only the hub can talk to them, for example
  `allow_from = ["192.168.1.10"]`. On the hub, set it to your LAN or VPN range. Loopback always works.
- Each node has its own token. Every person has their own account with a role (viewer, operator,
  admin) and can turn on two-factor sign-in (TOTP) with one-time recovery codes. Passwords are
  stored as Argon2 hashes. Sessions are HttpOnly, SameSite=Strict cookies, and each person can see
  and end theirs. Sign-ins and every change are kept in an audit log.
- Changes and consoles made with a session cookie must come from the panel's own origin, so other
  web apps on the same machine or domain cannot use your session (no CSRF, no cross-site
  WebSocket hijacking). Scripts and other hubs use the bearer token instead.
- Five wrong passwords from one address lock that address out for 15 minutes.
- The panel is served with a strict Content-Security-Policy (only its own scripts run), and API
  answers, including anything a node sends back through the hub, can never run as a page.
- The service runs as root by default so it can reach Docker and power control. The host shell is
  therefore a root shell; leave `host_shell` off unless you want that. Access to the Docker
  socket is root-equivalent too, so anyone with the panel password or an agent token effectively
  has root on that machine. Use a long panel password and keep `nexus.toml` private.

For development with `pnpm dev`, add `allowed_origins = ["http://localhost:3000"]` under `[panel]`
in your dev config, since the dev server runs on a different origin.

## API

All routes need `Authorization: Bearer <agent_token>` or a panel session.

| Method | Path | |
| --- | --- | --- |
| GET | `/api/v1/info` | Name, version, OS, enabled features, Docker version |
| GET | `/api/v1/system` | Current CPU, memory, disks, networks, temperatures |
| GET | `/api/v1/system/history` | Last 10 minutes of CPU, memory and network; `?since=<unix time>` returns only newer points |
| GET | `/api/v1/containers` | All containers |
| GET | `/api/v1/containers/{id}` | Docker inspect |
| GET | `/api/v1/containers/{id}/stats` | CPU, memory, network, PIDs |
| POST | `/api/v1/containers/{id}/{start\|stop\|restart\|pause\|unpause\|kill}` | Control |
| WS | `/api/v1/containers/{id}/logs?tail=N` | Log stream |
| WS | `/api/v1/containers/{id}/exec?cmd=&user=` | Console |
| WS | `/api/v1/shell` | Host shell |
| POST | `/api/v1/power/{reboot\|shutdown}` | Power |
| | `/api/v1/stacks`, `/images`, `/volumes`, `/networks`, `/registries`, `/jobs`, `/docker/usage` | Managing Docker; see [docs/docker.md](docs/docker.md) |
| POST | `/api/v1/backup/{run\|restore\|archives\|test}` | Backups, driven by the hub; see [docs/backups.md](docs/backups.md) |
| | `/api/v1/autoupdate`, `/autoupdate/run`, `/autoupdate/history` | Automatic updates; see [docs/updates.md](docs/updates.md) |
| GET | `/api/v1/network` | Devices and links found on this node's LAN, scan status |
| POST | `/api/v1/network/scan` | Start a scan now |
| GET, POST | `/api/v1/homeassistant` | Home Assistant instances with status, and ones found on the network; connect one |
| PUT, DELETE | `/api/v1/homeassistant/{id}` | Rename, change address or token; forget |
| POST | `/api/v1/homeassistant/{id}/{restart\|update}` | Restart; install an update entity |
| GET, POST | `/api/v1/homeassistant/{id}/backups` | List backups; back up now |
| GET | `/api/v1/homeassistant/{id}/logs?lines=N` | Last log lines |
| GET | `/api/v1/homeassistant/{id}/entities` | Entities and states |
| POST | `/api/v1/homeassistant/{id}/entities/{entity_id}/toggle` | Switch a light, switch, fan, input_boolean or automation |

On the hub, `/api/nodes/{node}/…` maps to `/api/v1/…` on that node (`local` is the hub itself),
plus `/api/auth/{login,logout,me}`, `/api/nodes` to list, add and remove nodes, and the dashboard:
`GET`/`PUT /api/dashboard` (layout and look, stored in `data_dir/dashboard.json`),
`GET /api/dashboard/icon?src=<icon name or image URL>` (fetched once from
[dashboard-icons](https://github.com/homarr-labs/dashboard-icons) or the URL, then served from
`data_dir/icons`), `GET /api/dashboard/icons` (names for the icon picker) and
`POST /api/dashboard/ping` (`{"urls": [...]}`, is each app answering).

Terminal WebSockets carry keystrokes and output as binary frames, and resizes as text frames:
`{"type":"resize","cols":120,"rows":32}`.

## Roadmap

- NAS and media server integrations (storage pools, SMART, Jellyfin/Plex status)
- Scheduled image updates
- Alerts (disk full, container down) with ntfy
- Prebuilt release binaries for amd64 and arm64
- Plugins: integrations by others as separate programs with scoped permissions, at no cost to the core

The earlier TypeScript version (observe-only, Next.js + PostgreSQL) is on the `release/1.0` branch.
