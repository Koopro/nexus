<p align="center">
  <img src="docs/assets/logo.svg" width="72" height="72" alt="">
</p>

<h1 align="center">Nexus</h1>

<p align="center">
  A self-hosted control panel for your Linux homelab.<br>
  Manage Docker, check what’s down and see which backups you can recover from across all your machines.
</p>

<p align="center">
  <a href="https://github.com/Koopro/nexus/releases"><img src="https://img.shields.io/github/v/release/Koopro/nexus?include_prereleases&label=release&color=10b981" alt="Latest release"></a>
  <a href="https://github.com/Koopro/nexus/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/Koopro/nexus/ci.yml?label=CI" alt="GitHub Actions CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="MIT license"></a>
</p>

[Quick start](#quick-start) · [Features](#features) · [Light on purpose](#light-on-purpose) · [Security](#security) · [Development](#development)

Nexus replaces the handful of tools a homelab usually collects (Portainer for Docker, Uptime Kuma
for checks, Homarr for a start page, a backup script, Watchtower) with one small program per
machine and one panel for all of them. It is written in Rust, needs no database, and uses about
as much memory as a single browser tab.

> **Alpha.** The installer uses the [latest release](https://github.com/Koopro/nexus/releases/latest).
> This page describes `dev`, so a few features may only arrive with the next release. The
> [changelog](CHANGELOG.md) says what is released and what is pending.

![Nexus overview showing the status of three machines](docs/screenshots/overview.png)

## Quick start

Nexus runs on Linux. Native packages use systemd and are built for **amd64**, **arm64** and **armv7**.
Start with one always-on machine as the hub. It also monitors itself, so you don’t need a second machine.

1. On the hub, download the installer and run it only after reviewing it:

   ```sh
   curl -fL https://github.com/Koopro/nexus/releases/latest/download/install.sh -o install.sh
   less install.sh
   sudo sh ./install.sh hub
   ```

2. Open the panel address printed by the installer (port `8790` by default), enter the one-time setup code
   and create your admin account. Keep it on your LAN or private VPN.
3. To add another machine, choose **Add a machine** in the panel. Run the generated command on that
   machine and select **Connect**. The command contains a node token; don’t share it.
   The machine downloads its package from your hub rather than GitHub.

<details>
<summary><strong>Run the hub with Docker Compose instead</strong></summary>

The supplied example uses host networking, the host PID namespace, a read-only host filesystem
mount and the Docker socket. Read [Security](#security) and review the Compose file before starting it.

```sh
curl -fL https://raw.githubusercontent.com/Koopro/nexus/main/compose.yaml -o compose.yaml
less compose.yaml
docker compose pull
docker compose up -d --no-build
docker compose logs nexus
```

Open the panel using the one-time setup code from the logs. Configuration and state live in the
`nexus-data` volume by default. See the [Docker guide](docs/docker.md) for managing workloads.

</details>

## Features

| | |
| --- | --- |
| **Machines** | CPU, memory, network, disks and temperatures for every machine, problems first. A [storage page](docs/storage.md) with nearly full disks on top, and a timeline per machine of alerts, updates and backups. |
| **Docker** | Containers, logs, consoles, images, volumes, networks and Compose stacks. Write YAML or use the [visual builder](docs/compose-workspace.md) with a change review, compare a stack with what is running, follow its live logs and search Docker Hub. Takes over stacks from Portainer. [Docker guide](docs/docker.md) |
| **Monitoring** | HTTP, TCP, ping, DNS and container checks, [Cronjob check-ins](docs/cron-checks.md), maintenance windows and public status pages. A second hub can [watch the first](docs/monitoring.md#watch-a-nexus-hub-from-a-second-hub). [Monitors](docs/monitoring.md) |
| **Alerts** | High CPU, full disks, hot Pis, offline machines, stopped containers. Sent via ntfy, Discord, Telegram, Gotify, email or webhook. Group linked alerts, save views and take on an incident without muting it. [Alerts](docs/alerts.md) |
| **Backups** | Volumes, stacks, folders and Nexus's own settings on a schedule, to a folder, SMB, NFS or SFTP. Shows overdue plans and uncovered volumes, and asks you to review every restore. An opt-in [restore drill](docs/restore-drill.md) test-restores PostgreSQL and MongoDB backups in an isolated copy. [Backups](docs/backups.md) |
| **Databases** | Private PostgreSQL and MongoDB stacks in a few clicks, one list of every database on every machine, and an opt-in browser for reading rows and editing single fields. [Databases](docs/databases.md) |
| **Services** | A [service passport](docs/service-passport.md) per container: machine, stack, volumes, backup plans, dependencies, a note and an optional runbook. |
| **Updates** | Container updates on a schedule with rollback, and a [review](docs/update-preflight.md) of what is affected before a manual one. Nexus updates itself with signed releases, the hub last, with single machines held back if you want. [Container updates](docs/updates.md) · [Nexus updates](docs/updating.md) |
| **Start page** | App tiles with status lights, widgets, bookmarks and search. Add apps from running containers or [import Homepage labels](docs/homepage-import.md). |
| **Home network** | A [network map](docs/network-map.md) with switch ports, [Wake-on-LAN](docs/wake-on-lan.md) with schedules, [Home Assistant](docs/homeassistant.md) status, updates and backups, and [Jellyfin](docs/jellyfin.md) playback counts. |
| **People** | Viewer, operator and admin accounts, two-factor sign-in and an audit log. English or German, light or dark, `Ctrl+K` to jump anywhere. [Users and roles](docs/users.md) |

Everything beyond the basics is optional. The hub runs fine without the Compose builder, Docker Hub
search, database tools or integrations, and the two that touch database contents stay off until
you turn them on.

<details>
<summary><strong>More screenshots</strong></summary>

![Machine dashboard](docs/screenshots/node.png)
![Container management](docs/screenshots/containers.png)
![Start page](docs/screenshots/dashboard.png)
![Uptime monitors](docs/screenshots/monitors.png)

</details>

## Light on purpose

Nexus is one process per machine: no database server, Node.js or Python at runtime. Measured on
x86_64 Linux with nothing configured:

| | Program | Memory, idle |
| --- | --- | --- |
| **Nexus** (agent and panel) | **15.7 MB** binary, 6.6 MB compressed, panel 250 KB on first load | **12–15 MB** |
| Portainer CE | 46 MB image download | 17 MB |
| Uptime Kuma 2 | 619 MB image download | 108 MB |
| Homarr 1.x | 219 MB image download | not measured |

CI fails any change that pushes the binary, the panel or idle memory past the
[size budgets](scripts/size-budget.env).

## Security

Treat Nexus like SSH, not a public website. Keep the **admin panel and agent endpoints** on a trusted
LAN or private VPN; don’t port-forward them. Use HTTPS for the panel and restrict agents to the hub’s
address. Node traffic is plain HTTP by default; plan for that when connecting machines across networks.

- The native service runs as root by default. Docker socket access is also root-equivalent. Only give
  control to trusted operators and protect node tokens, config files and backups.
- Use individual accounts and the least powerful role needed. Host shell and host power controls
  remain off until enabled. Database browsing and restore drills are separately opt-in.
- Signed release verification applies to Nexus fleet updates. Before doing any update or restore, make
  sure you have a backup you can actually recover from.

Nexus itself is not a substitute for off-host backups. Its own configuration and data should be
recoverable without a running hub.

Read [configuration and hardening](docs/configuration.md) before deploying beyond a test machine.

## How it runs

One Rust binary runs on each machine. The hub serves a static Nuxt panel and forwards browser
requests to its own API and to enrolled agents. Node tokens stay out of the browser. PostgreSQL and
MongoDB only run when you create them.

For a native installation, `sudo nexusctl status` shows the service state, `sudo nexusctl logs` follows
the log and `sudo nexusctl setup-code` shows the hub setup code again. `sudo nexusctl uninstall` removes
the service while keeping its data; `--purge` deletes the data too. See [updating and rollback](docs/updating.md).

## Development

- [Build from source and run locally](docs/development.md)
- [API reference](docs/api.md) · [Translations](docs/i18n.md)
- [Feature backlog](docs/roadmap.md) · [Changelog](CHANGELOG.md)
- [Contributing](CONTRIBUTING.md) · [MIT license](LICENSE)

App icons are from [Dashboard Icons](https://github.com/homarr-labs/dashboard-icons); UI icons are from
[Lucide](https://lucide.dev).
