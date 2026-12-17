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
| Containers | List with filter, start, stop, restart; Compose stack names; per-container CPU, memory and network |
| Logs | Live log stream (last 500 lines, then follows) |
| Console | Interactive terminal inside a container (bash, or sh), with custom command and user |
| Host terminal | Shell on the machine itself (off by default) |
| Power | Reboot and shut down, with confirmation (off by default) |
| Nodes | Add a Pi or NAS by address and token; the hub tests the connection before saving |
| Network map | Finds every device on the LAN (router, switches, access points, NAS, PCs, phones, TVs, smart home) and draws the network as an interactive map; managed switches show which port each device is on; new and offline devices stand out |

## Build

You need Rust (stable) and Node.js 22 with pnpm.

```sh
cd agent && cargo build --release            # -> agent/target/release/nexus
cd ../panel && pnpm install && pnpm build     # -> panel/.output/public
```

For a Raspberry Pi (64-bit OS), build on the Pi itself with the same `cargo build --release`, or
cross-compile from another machine with [cross](https://github.com/cross-rs/cross):
`cross build --release --target aarch64-unknown-linux-gnu`. CI also builds an arm64 binary.

## Install

Nexus runs on every machine you want to see. One of them, the **hub**, also serves the web
panel; put it on something that is always on (home server, NAS, Pi). Every other machine runs it
as an **agent** without the panel. Your desktop needs nothing: you just open the panel.

On the hub:

```sh
sudo ./scripts/install.sh hub
```

It prints the panel address and a one-time **setup code**. Open the address, enter the code and
choose the panel password. The setup guide then walks you through adding machines, the network
map and a security check. (Show the code again with `sudo cat /var/lib/nexus/setup-code`; it is
also in the log. Ten wrong codes lock setup until Nexus restarts. A `panel.password_hash` in
nexus.toml skips browser setup.)

For each other machine (Pi, NAS), the panel's **Add a machine** guide gives you the exact
commands, with a token it created, so nothing has to be copied back. By hand it is:

```sh
sudo ./scripts/install.sh agent   # or: sudo NEXUS_AGENT_TOKEN=<hex> ./scripts/install.sh agent
```

Without a preset token the agent install prints its address and token; add it under **Manage machines**.

The script installs `/usr/local/bin/nexus`, writes `/etc/nexus/nexus.toml` (mode 600) with a fresh
token, and starts the `nexus` systemd service. Port 8790 by default.

Prefer Docker for the hub? `compose.yaml` runs it with host networking and the Docker socket;
create `./nexus.toml` first. Native install gives the most accurate disk stats.

## Configuration

See [`deploy/nexus.example.toml`](deploy/nexus.example.toml). Useful commands:

```sh
nexus gen-token            # new agent token
nexus hash-password        # reads a password on stdin, prints the hash for panel.password_hash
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
- Each node has its own token. The panel password is stored as an Argon2 hash. Sessions are
  HttpOnly, SameSite=Strict cookies.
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
plus `/api/auth/{login,logout,me}` and `/api/nodes` to list, add and remove nodes.

Terminal WebSockets carry keystrokes and output as binary frames, and resizes as text frames:
`{"type":"resize","cols":120,"rows":32}`.

## Roadmap

- NAS and media server integrations (storage pools, SMART, Jellyfin/Plex status)
- Compose stack actions (up, down, pull and recreate)
- Image updates and pruning
- Alerts (disk full, container down) with ntfy
- Prebuilt release binaries for amd64 and arm64

The earlier TypeScript version (observe-only, Next.js + PostgreSQL) is on the `release/1.0` branch.
