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

On the machine that should serve the panel (the hub):

```sh
sudo ./scripts/install.sh hub
```

On each other machine (Pi, NAS), with just the binary built:

```sh
sudo ./scripts/install.sh agent
```

The agent install prints its address and token. Open the panel, go to **Nodes**, and add it.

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
```

## Development

```sh
# Terminal 1: a hub on 127.0.0.1:8790 (create a dev config with the commands above)
cd agent && cargo run -- --config ./nexus.dev.toml

# Terminal 2: the panel with hot reload, proxying /api to the hub
cd panel && pnpm dev
```

`cargo test`, `cargo clippy`, and `pnpm typecheck` run in CI.

## Security

Nexus can run commands on your machines, so treat it like SSH:

- Keep it on your LAN or behind a VPN such as Tailscale or WireGuard. Do not port-forward it.
- Agent-to-agent traffic is plain HTTP on your LAN by default. Put an HTTPS reverse proxy in front
  if the network is not trusted, and set `secure_cookies = true` on the hub.
- Each node has its own token. The panel password is stored as an Argon2 hash. Sessions are
  HttpOnly, SameSite=Strict cookies.
- The service runs as root by default so it can reach Docker and power control. The host shell is
  therefore a root shell; leave `host_shell` off unless you want that.

## API

All routes need `Authorization: Bearer <agent_token>` or a panel session.

| Method | Path | |
| --- | --- | --- |
| GET | `/api/v1/info` | Name, version, OS, enabled features, Docker version |
| GET | `/api/v1/system` | Current CPU, memory, disks, networks, temperatures |
| GET | `/api/v1/system/history` | Last 10 minutes of CPU, memory and network |
| GET | `/api/v1/containers` | All containers |
| GET | `/api/v1/containers/{id}` | Docker inspect |
| GET | `/api/v1/containers/{id}/stats` | CPU, memory, network, PIDs |
| POST | `/api/v1/containers/{id}/{start\|stop\|restart\|pause\|unpause\|kill}` | Control |
| WS | `/api/v1/containers/{id}/logs?tail=N` | Log stream |
| WS | `/api/v1/containers/{id}/exec?cmd=&user=` | Console |
| WS | `/api/v1/shell` | Host shell |
| POST | `/api/v1/power/{reboot\|shutdown}` | Power |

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
