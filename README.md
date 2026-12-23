<p align="center">
  <img src="docs/assets/logo.svg" width="72" height="72" alt="">
</p>

<h1 align="center">Nexus</h1>

<p align="center">
  A self-hosted control panel for the servers in your home.<br>
  Stats, Docker, uptime checks, backups, databases and a start page for every machine on your network, in one place.
</p>

<p align="center">
  <a href="https://github.com/Koopro/nexus/releases"><img src="https://img.shields.io/github/v/release/Koopro/nexus?include_prereleases&label=release&color=10b981" alt="Latest release"></a>
  <a href="https://github.com/Koopro/nexus/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/Koopro/nexus/ci.yml?branch=main&label=CI" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="MIT license"></a>
  <img src="https://img.shields.io/badge/platform-amd64%20%7C%20arm64%20%7C%20armv7-555" alt="amd64, arm64, armv7">
  <img src="https://img.shields.io/badge/idle%20memory-~14%20MB-10b981" alt="About 14 MB of memory when idle">
  <img src="https://img.shields.io/badge/Rust-agent-b7410e?logo=rust&logoColor=white" alt="Rust">
  <img src="https://img.shields.io/badge/Nuxt-panel-00dc82?logo=nuxt&logoColor=white" alt="Nuxt">
</p>

<p align="center">
  <img src="docs/screenshots/overview.png" alt="The Nexus overview with three machines" width="860">
</p>

Nexus covers what you would otherwise run Portainer, Uptime Kuma and Homarr for, plus backups and
automatic updates, with one login for all your machines. It is a small Rust program on every
machine and a web panel on one of them, and it needs less memory than any one of those tools.

> **Alpha.** Nexus 1.0 is usable and tested, but still young. Back up what matters and expect
> rough edges. The [changelog](CHANGELOG.md) lists what each release brings.

## What it does

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/assets/icons/gauge.svg" width="22" align="left">&nbsp;<b>Live stats</b><br>
      CPU, memory, network, disks and temperatures per machine, live and over the last 30 days.
      Problems such as a full disk or a crashed container show up first on the overview.
    </td>
    <td width="50%" valign="top">
      <img src="docs/assets/icons/container.svg" width="22" align="left">&nbsp;<b>Docker</b><br>
      Start, stop, edit and update containers, read logs, open a console. Compose stacks, built
      by hand, visually or <a href="docs/docker.md#stacks-from-git">from Git</a> and compared with what is running, images with Docker Hub search
      and a <a href="docs/docker.md#security-check">security check</a>, volumes and networks. Takes over stacks you started with Portainer.
    </td>
  </tr>
  <tr>
    <td valign="top">
      <img src="docs/assets/icons/activity.svg" width="22" align="left">&nbsp;<b>Uptime monitors</b><br>
      HTTP, TCP, ping, DNS and container checks, <a href="docs/cron-checks.md">Cronjob check-ins</a>,
      planned or <a href="docs/monitoring.md#maintenance">quick maintenance</a> and public status
      pages. A <a href="docs/monitoring.md#watch-a-nexus-hub-from-a-second-hub">second hub</a> can
      watch the main one. <a href="docs/monitoring.md#coming-from-uptime-kuma">Imports</a> your
      Uptime Kuma monitors.
    </td>
    <td valign="top">
      <img src="docs/assets/icons/bell.svg" width="22" align="left">&nbsp;<b>Alerts</b><br>
      High CPU, full or <a href="docs/storage.md#health">failing disks</a>, hot Pis, machines that go offline, containers that stop or
      keep restarting, <a href="docs/alerts.md#disks-and-system-services">system services</a> that fail, new devices on your network. Sent
      <a href="docs/monitoring.md#phones-and-browsers">to your phone</a>, ntfy, Discord, Telegram, Gotify, email
      or webhook, in English or German, plus a <a href="docs/alerts.md#weekly-report">weekly report</a>. <a href="docs/alerts.md#group-linked-alerts">Group</a>
      linked alerts, <a href="docs/alerts.md#saved-alert-views">save views</a> and
      <a href="docs/alerts.md#acknowledge-an-active-alert">take on an incident</a> without muting it.
    </td>
  </tr>
  <tr>
    <td valign="top">
      <img src="docs/assets/icons/archive.svg" width="22" align="left">&nbsp;<b>Backups</b><br>
      Volumes, stacks, folders and the Nexus settings on a schedule, to a folder, an SMB or NFS
      share or an SFTP server, <a href="docs/backups.md#encryption">encrypted</a> if you want. Flags overdue backups, shows which volumes are covered and asks
      you to review a restore before it writes. An optional
      <a href="docs/restore-drill.md">drill</a> test-restores database backups in an isolated copy.
    </td>
    <td valign="top">
      <img src="docs/assets/icons/refresh-cw.svg" width="22" align="left">&nbsp;<b>Updates</b><br>
      Keeps containers on the newest image and rolls back when the new one fails. Before a manual
      update it shows what is affected. Nexus updates itself too: release notes in the
      panel, one button, signed releases, every machine, with single machines held back if you want.
    </td>
  </tr>
  <tr>
    <td valign="top">
      <img src="docs/assets/icons/layout-grid.svg" width="22" align="left">&nbsp;<b>Start page</b><br>
      Your apps as tiles with icons and a status light, bookmarks, widgets, key values from
      plugins, search and notes. Add Nexus to your phone's home screen and it opens like an app.
      Drag to arrange, add apps straight from running containers or
      <a href="docs/homepage-import.md">import Homepage labels</a>.
    </td>
    <td valign="top">
      <img src="docs/assets/icons/network.svg" width="22" align="left">&nbsp;<b>Network map</b><br>
      Finds the devices on your LAN and draws them as a map. Managed switches show which port each
      device is on. No root, no nmap.
    </td>
  </tr>
  <tr>
    <td valign="top">
      <img src="docs/assets/icons/house.svg" width="22" align="left">&nbsp;<b>Home Assistant</b><br>
      Status, updates, backups, the log, lights, switches, automations and core settings of your
      Home Assistant, as a plugin. Restart, install updates and back up from Nexus.
    </td>
    <td valign="top">
      <img src="docs/assets/icons/power.svg" width="22" align="left">&nbsp;<b>Wake-on-LAN and power cuts</b><br>
      Switch on sleeping PCs, servers and NAS boxes with one click or on a weekly schedule, from
      any network a Nexus machine is in. In a <a href="docs/power-cut.md">power cut</a>, Nexus shuts them
      down in order before the UPS is empty.
    </td>
  </tr>
  <tr>
    <td valign="top">
      <img src="docs/assets/icons/puzzle.svg" width="22" align="left">&nbsp;<b>Plugins</b><br>
      Use Home Assistant, Jellyfin, Sonarr, Radarr, Immich and Paperless-ngx from Nexus: status, actions and settings, without
      their own dashboards. Packages hold no code, are signed
      and only do what an admin approved. <a href="docs/plugins.md">Write your own</a>.
    </td>
    <td valign="top">
      <img src="docs/assets/icons/apps.svg" width="22" align="left">&nbsp;<b>Apps in one click</b><br>
      Jellyfin, Immich, Nextcloud, Home Assistant and more, installed without knowing Docker,
      ports or IP addresses. <a href="docs/apps.md">Pick one</a>, answer a question or two and
      press Open when it is ready.
    </td>
  </tr>
  <tr>
    <td valign="top">
      <img src="docs/assets/icons/database.svg" width="22" align="left">&nbsp;<b>Databases</b><br>
      Private PostgreSQL and MongoDB stacks in two clicks, every database on every machine in one
      list, and an opt-in browser to read and edit single records.
    </td>
    <td valign="top">
      <img src="docs/assets/icons/hard-drive.svg" width="22" align="left">&nbsp;<b>Storage and timeline</b><br>
      Free space on every machine with nearly full disks first, when a disk will be full, the health
      of drives, RAID and ZFS, and a timeline per machine of
      alerts, updates and backups. <a href="docs/service-passport.md">Service info</a> shows a
      container's volumes, backups and dependencies.
    </td>
  </tr>
  <tr>
    <td valign="top">
      <img src="docs/assets/icons/users.svg" width="22" align="left">&nbsp;<b>Users and 2FA</b><br>
      Accounts for everyone in the house, with viewer, operator and admin roles, two-factor
      sign-in and an audit log of who changed what. <a href="docs/users.md#api-keys">API keys</a> for
      scripts, limited and with an end date.
    </td>
    <td valign="top">
      <img src="docs/assets/icons/languages.svg" width="22" align="left">&nbsp;<b>Yours to adjust</b><br>
      English or German, light or dark, accent color and start page. Host shell and power
      control only if you turn them on.
    </td>
  </tr>
</table>

<p align="center">
  <img src="docs/screenshots/node.png" alt="A machine's dashboard" width="49%">
  <img src="docs/screenshots/containers.png" alt="Containers on a machine" width="49%">
</p>
<p align="center">
  <img src="docs/screenshots/dashboard.png" alt="The start page" width="49%">
  <img src="docs/screenshots/monitors.png" alt="Uptime monitors" width="49%">
</p>
<p align="center">
  <img src="docs/screenshots/databases.png" alt="Databases across all machines" width="49%">
  <img src="docs/screenshots/storage.png" alt="Storage across all machines" width="49%">
</p>

The sidebar is grouped by what you do: the overview and start page on top, then *Monitoring*
(monitors, alerts), *Tools* (databases, storage, backups, network map, Wake-on-LAN, power cut, plugins) and your
machines. Admin pages fold into *Administration*; your account, look, language and sign-out sit
behind your name at the bottom. <kbd>Ctrl</kbd> <kbd>K</kbd> jumps
anywhere and also restarts a container or runs a backup.

## Install

Nexus runs on Linux with systemd, on amd64, arm64 (Raspberry Pi 3, 4 and 5 with a 64-bit OS) and
armv7 (32-bit Raspberry Pi OS). The builds are static, so the distribution doesn't matter.

**1. The hub.** Pick the machine that is always on. It runs Nexus and serves the panel:

```sh
curl -fsSL https://github.com/Koopro/nexus/releases/latest/download/install.sh | sudo sh -s hub
```

Prefer to read it first? `curl -fLO …/install.sh`, look through it, then `sudo sh install.sh hub`.

If Docker is missing, it offers to install that too. It ends with a link: open it on your PC or
phone and choose a password. After that the panel is also at **http://nexus.local:8790**, so there
is no IP address to remember.

The setup then asks how you want to use Nexus. *I just want it to work* shows the few pages you need
day to day and explains problems in plain words; *I know my way around* shows them all. You can switch
any time in the menu behind your name.

**2. Every other machine.** In the panel, go to **Add a machine** and copy the one command it shows.
Run it on the Pi or NAS, and the machine appears in the panel by itself. It downloads Nexus from
your hub, so it doesn't need internet access.

**From work or on the road:** open **Remote access** in the panel and press one button. It connects
your own devices through Tailscale, a private encrypted network, without opening router ports.
Rented servers join the same way ([docs/remote-access.md](docs/remote-access.md)).

<details>
<summary><b>With Docker instead</b></summary>

```sh
curl -fsSLO https://raw.githubusercontent.com/Koopro/nexus/main/compose.yaml
docker compose up -d
docker compose logs nexus   # shows the setup code
```

The first start writes its config into the `nexus-data` volume. Set `NEXUS_ROLE: agent` and
`NEXUS_AGENT_TOKEN` in `compose.yaml` to run a machine that another hub controls. A native install
reports disk usage more accurately.
</details>

<details>
<summary><b>Updating and removing</b></summary>

**Nexus updates** in the panel updates eligible machines with one button, the hub last. Admins can
hold individual machines back from future Nexus fleet updates without stopping them or changing
Docker updates. Each selected machine checks the release's signature with its own key first. If the new one keeps failing, native rollback also restores
the hub panel and download bundle, once both versions support it ([docs/updating.md](docs/updating.md)).

The installer also stays on each machine as `nexusctl`:

```sh
sudo nexusctl update             # newest version (other machines fetch it from the hub)
sudo nexusctl status             # version, role, service state, address
sudo nexusctl setup-code         # show the hub's setup code again
sudo nexusctl logs               # follow the log
sudo nexusctl private            # rented server: only your own Tailscale devices reach Nexus
sudo nexusctl uninstall          # remove Nexus, keep its settings and data
sudo nexusctl uninstall --purge  # remove everything
```
</details>

<details>
<summary><b>What the installer puts where</b></summary>

| | |
| --- | --- |
| `/usr/local/bin/nexus`, `nexusctl` | the program and the installer |
| `/etc/nexus/nexus.toml` | settings, readable by root only; written once, never overwritten |
| `/var/lib/nexus` | machines, users, monitors, backups, dashboard |
| `/usr/share/nexus` | the panel, and the builds the hub hands to other machines |
| `nexus.service` | systemd service on port 8790 |

Downloads are checked against `SHA256SUMS`.
</details>

## Opt-in extras

Everything here stays out of the way until you use it. The two that touch database contents are
off until you switch them on in `[features]` of the hub's `nexus.toml`, and so are system services on
each machine.

| | |
| --- | --- |
| [Database browser](docs/databases.md) | `database_browser = true`. Admins only, over HTTPS or loopback, with a separate restricted database account. Reads pages of rows or documents and edits single fields; no SQL console, inserts or deletes. The password is never stored. |
| [Restore drill](docs/restore-drill.md) | `restore_drill = true`. Restores a PostgreSQL or MongoDB volume backup into an isolated copy and checks it, without touching the live database. |
| [System services](docs/alerts.md#disks-and-system-services) | `services = true` on a machine. Lists its systemd services, alerts when one fails, and lets operators restart it. |
| [Visual Compose builder](docs/compose-workspace.md) | Assemble services, save a draft that doesn't start, review the change before deploying. |
| [Service runbooks](docs/service-passport.md) | Plain-text troubleshooting notes, links and a checklist per service. |
| [Diagnostic export](docs/diagnostic-summary.md) | A small redacted JSON file per machine: no host names, addresses, tokens or accounts. You see the exact bytes before downloading. |

## Light on purpose

Nexus itself runs as one process, with no database server, Node or Python required at runtime.
Database stacks run only if you create them. Measured on x86_64 Linux,
fresh installs with nothing configured:

| | Download | On disk | Memory, idle |
| --- | --- | --- | --- |
| **Nexus**, native | **9 MB** | **22 MB** | **12–15 MB** |
| Portainer CE | 46 MB | 202 MB | 17 MB |
| Uptime Kuma 2 | 619 MB | 2.5 GB | 108 MB |
| Homarr 1.x | 219 MB | not measured | not measured |

The panel's first load is about 250 KB. CI fails any change that makes the binary, the panel or the
idle memory grow past [scripts/size-budget.env](scripts/size-budget.env).

## How it fits together

```
Browser ──► Hub (nexus + panel) ──► its own agent API
                    │
                    ├──► Raspberry Pi (nexus)
                    └──► NAS          (nexus)
```

Every machine runs the same `nexus` binary. The hub also serves the panel, handles sign-in and
forwards requests to the other machines with each one's token. Tokens stay on the hub and never
reach the browser. Logs and consoles stream over WebSockets along the same path.

## Security

Nexus can run commands on your machines, so treat it like SSH: keep it on your LAN or behind a
VPN (the panel sets up Tailscale for you), and don't forward its port to the internet. Host shell and
reboot stay off until you turn them on, and so do system services, the database browser and restore drill.
Nexus runs as root and talks to the Docker socket, so give admin and operator roles only to
people you would give SSH. Sign-in supports two-factor codes and is rate-limited,
the panel only accepts changes from its own origin and runs under a strict
Content-Security-Policy, and updates are only installed when their signature checks out. Details
and every setting are in [docs/configuration.md](docs/configuration.md).

## Documentation

| | |
| --- | --- |
| [Configuration and security](docs/configuration.md) | every setting in `nexus.toml`, hardening |
| [Users, roles and 2FA](docs/users.md) | accounts, roles, two-factor sign-in, API keys, audit log |
| [Remote access](docs/remote-access.md) | Nexus from outside your home, rented servers |
| [Apps](docs/apps.md) | installing apps in one click, folders, passwords, removing |
| [Docker](docs/docker.md) | stacks, stacks from Git, images and their security check, networks, moving off Portainer, live stack logs |
| [Compose workspace](docs/compose-workspace.md) | optional visual drafts, scoped review, read-only live comparison and image discovery |
| [Service passports](docs/service-passport.md) | direct service dependencies, volume backup plans, operator notes and optional runbooks |
| [Databases](docs/databases.md) | private PostgreSQL and MongoDB stacks, inventory, browsing and record editing |
| [Restore drill](docs/restore-drill.md) | test-restoring database backups in an isolated copy |
| [Container updates](docs/updates.md) | update policies, schedules, rollback |
| [Manual update review](docs/update-preflight.md) | affected containers, backup and monitor evidence |
| [Diagnostic export](docs/diagnostic-summary.md) | exact local preview and redacted download |
| [Plugins](docs/plugins.md) | Home Assistant, Jellyfin, Sonarr, Immich and other apps in Nexus; security; writing a package |
| [Cronjob checks](docs/cron-checks.md) | optional authenticated completion signals and late-job alerts |
| [Uptime monitoring](docs/monitoring.md) | checks, notifications, messages on your phone, maintenance, status pages, Uptime Kuma import |
| [Device alerts](docs/alerts.md) | CPU, memory, disk, temperature, offline, restart, disk health, service and network rules, language, weekly report |
| [Storage](docs/storage.md) | free space, when a disk will be full, health of drives, RAID and ZFS, Docker usage |
| [Backups](docs/backups.md) | plans, destinations, encryption, backup freshness, volume coverage, and a review before restoring |
| [Home Assistant](docs/homeassistant.md) | the Home Assistant plugin, moving from the built-in page |
| [Wake-on-LAN](docs/wake-on-lan.md) | devices, schedules, waking across networks |
| [Power cut](docs/power-cut.md) | UPS through NUT, shutting machines down in order |
| [Network map](docs/network-map.md) | how devices and switch ports are found |
| [Updating Nexus](docs/updating.md) | self-update, signing releases |
| [API](docs/api.md) | HTTP and WebSocket routes |
| [Building and developing](docs/development.md) | build from source, cross-compile, releases |
| [Homepage import](docs/homepage-import.md) | start-page shortcuts from existing Homepage Docker labels |
| [Translations](docs/i18n.md) | adding a language or texts |

Contributions are welcome; the house rules are in [CONTRIBUTING.md](CONTRIBUTING.md).

## Roadmap

The [feature backlog](docs/roadmap.md) collects ideas with first sketches; entries there are
proposals, not shipped features. Longer-term directions include more official plugins (Plex,
for example) and a `nexus plugin check` command for people who write plugins.

## Built with

[Rust](https://www.rust-lang.org) with axum, tokio, bollard and sysinfo for the agent.
[Nuxt 4](https://nuxt.com) and [Nuxt UI](https://ui.nuxt.com) for the panel.
Icons from [Lucide](https://lucide.dev), app icons from
[dashboard-icons](https://github.com/homarr-labs/dashboard-icons).

Nexus is released under the [MIT license](LICENSE).

`main` holds the latest release; new work lands on `dev` first.
