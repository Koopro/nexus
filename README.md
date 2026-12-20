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

[Quick start](#quick-start) · [Features](#features) · [Security](#security) · [Development](#development)

> **Alpha.** The installer below uses the [latest published release](https://github.com/Koopro/nexus/releases/latest).
> `dev` documents work for the next release, so some features on this page may not be in the
> download yet. See the [changelog](CHANGELOG.md) for what’s released and what’s pending.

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

| Area | What you can do |
| --- | --- |
| **Machines** | See CPU, RAM, network, temperatures and disk pressure. Open a machine’s timeline to correlate alerts, updates and backup results. [Storage](docs/storage.md) includes an optional short, in-tab trend and on-demand Docker usage. |
| **Docker & Compose** | Manage containers, images, networks and volumes; open a console or follow a stack’s live logs. Keep editing YAML by hand or use optional [visual drafts, scoped change review, live comparison and Docker Hub search](docs/compose-workspace.md). The live comparison covers supported plans, not arbitrary YAML. [Docker guide](docs/docker.md) |
| **Monitoring & alerts** | Run HTTP, TCP, ping, DNS or Docker checks; publish a status page; receive alerts via ntfy, Discord, Telegram, Gotify, email or webhooks. Quick maintenance mutes up/down notifications, not the checks or their history. Group explicitly linked device alerts, save browser-local views and acknowledge incidents without silencing them. [Monitors](docs/monitoring.md) · [Alerts](docs/alerts.md) |
| **Backups & recovery** | Back up Docker volumes, stacks, folders and Nexus settings to local folders, SMB/NFS shares or SFTP. Distinguish **a plan exists**, **a backup succeeded** and **a restore drill passed**. Review the destination before a restore; opt into isolated drills for supported PostgreSQL and MongoDB backups. [Backups](docs/backups.md) · [Restore drills](docs/restore-drill.md) |
| **Databases** | Provision private PostgreSQL or MongoDB stacks, see them in a fleet-wide inventory and opt into browsing rows or documents. The admin editor is limited to single-field edits with a restricted database account; there’s no arbitrary query console. [Databases](docs/databases.md) |
| **Services & integrations** | Record dependencies, volume backup links, notes and manual runbooks. Use a second hub to [watch the first](docs/monitoring.md#watch-a-nexus-hub-from-a-second-hub), accept private [Cronjob check-ins](docs/cron-checks.md) or inspect aggregate [Jellyfin playback counts](docs/jellyfin.md) on demand. [Service passports](docs/service-passport.md) |
| **Start page & network** | Arrange app shortcuts, widgets and bookmarks, or [import Homepage labels](docs/homepage-import.md). Map local devices and supported switch ports, use Wake-on-LAN and manage supported Home Assistant installations. [Network map](docs/network-map.md) · [Wake-on-LAN](docs/wake-on-lan.md) · [Home Assistant](docs/homeassistant.md) |
| **Updates & diagnostics** | Review manual Docker updates and define container update policies. Run signed Nexus fleet updates with the hub last and hold individual nodes back. Preview and download redacted diagnostics locally. [Docker updates](docs/updates.md) · [Update review](docs/update-preflight.md) · [Nexus updates](docs/updating.md) · [Diagnostics](docs/diagnostic-summary.md) |
| **Access & appearance** | Separate viewer, operator and admin accounts; optional two-factor authentication and an audit log. English or German, light or dark, adjustable accents and a command palette (`Ctrl+K`). [Users and roles](docs/users.md) |

Use the features you need. The visual Compose builder, registry search, database editing, restore drills
and integrations are not required to run the hub or manage an existing stack.

<details>
<summary><strong>More screenshots</strong></summary>

![Machine dashboard](docs/screenshots/node.png)
![Container management](docs/screenshots/containers.png)
![Start page](docs/screenshots/dashboard.png)
![Uptime monitors](docs/screenshots/monitors.png)

</details>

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
requests to its own API and to enrolled agents. Node tokens stay out of the browser. Nexus itself
doesn’t need a database server, Node.js or Python at runtime. PostgreSQL and MongoDB only run when
you provision them.

CI enforces [size budgets](scripts/size-budget.env) for the binary, compressed panel and idle memory.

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
