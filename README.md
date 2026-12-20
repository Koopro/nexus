<p align="center">
  <img src="docs/assets/logo.svg" width="72" height="72" alt="">
</p>

<h1 align="center">Nexus</h1>

<p align="center">
  A self-hosted control panel for the servers in your home.<br>
  Stats, Docker, uptime checks, backups and a start page for every machine on your network, in one place.
</p>

<p align="center">
  <a href="https://github.com/Koopro/nexus/releases"><img src="https://img.shields.io/github/v/release/Koopro/nexus?include_prereleases&label=release&color=10b981" alt="Latest release"></a>
  <a href="https://github.com/Koopro/nexus/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/Koopro/nexus/ci.yml?branch=main&label=CI" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="MIT license"></a>
  <img src="https://img.shields.io/badge/platform-amd64%20%7C%20arm64%20%7C%20armv7-555" alt="amd64, arm64, armv7">
  <img src="https://img.shields.io/badge/idle%20memory-~13%20MB-10b981" alt="About 13 MB of memory when idle">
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
> rough edges.

## What it does

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/assets/icons/gauge.svg" width="22" align="left">&nbsp;<b>Live stats</b><br>
      CPU, memory, network, disks and temperatures per machine, with ten minutes of history.
      Problems such as a full disk or a crashed container show up first on the overview.
    </td>
    <td width="50%" valign="top">
      <img src="docs/assets/icons/container.svg" width="22" align="left">&nbsp;<b>Docker</b><br>
      Start, stop, edit and update containers, read logs, open a console. Compose stacks, images,
      volumes and networks. Takes over stacks you started with Portainer.
    </td>
  </tr>
  <tr>
    <td valign="top">
      <img src="docs/assets/icons/activity.svg" width="22" align="left">&nbsp;<b>Uptime monitors</b><br>
      HTTP, TCP, ping, DNS and container checks, planned maintenance and public status pages. Optional
      <a href="docs/monitoring.md#maintenance">quick maintenance</a> mutes selected outage notifications without hiding downtime. A
      <a href="docs/monitoring.md#watch-a-nexus-hub-from-a-second-hub">second-hub monitor</a> can watch the main hub over your LAN or VPN.
    </td>
    <td valign="top">
      <img src="docs/assets/icons/bell.svg" width="22" align="left">&nbsp;<b>Alerts</b><br>
      High CPU, full disks, hot Pis, machines that go offline, containers that stop. Sent via
      ntfy, Discord, Telegram, Gotify, email or webhook. Use <a href="docs/alerts.md#saved-alert-views">saved browser filters</a>
      or <a href="docs/alerts.md#acknowledge-an-active-alert">acknowledge an active incident</a> without muting it. An optional
      <a href="docs/alerts.md#group-linked-alerts">grouped view</a> uses explicit service dependencies without muting alerts.
    </td>
  </tr>
  <tr>
    <td valign="top">
      <img src="docs/assets/icons/archive.svg" width="22" align="left">&nbsp;<b>Backups</b><br>
      Volumes, stacks, folders and the Nexus settings on a schedule, to a folder, an SMB or NFS
      share or an SFTP server. Flag overdue backups, review volume backup coverage on demand,
      and check restore targets before writing.
    </td>
    <td valign="top">
      <img src="docs/assets/icons/refresh-cw.svg" width="22" align="left">&nbsp;<b>Updates</b><br>
      Keeps containers on the newest image and rolls back when the new one fails. Nexus updates
      itself too: one button, signed releases, every machine.
    </td>
  </tr>
  <tr>
    <td valign="top">
      <img src="docs/assets/icons/layout-grid.svg" width="22" align="left">&nbsp;<b>Start page</b><br>
      Your apps as tiles with icons and a status light, bookmarks, widgets, search and notes.
      Drag to arrange, and add apps straight from running containers.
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
      Status, updates, backups, logs and entities of every Home Assistant on your network, with
      restart and "back up now".
    </td>
    <td valign="top">
      <img src="docs/assets/icons/power.svg" width="22" align="left">&nbsp;<b>Wake-on-LAN</b><br>
      Switch on sleeping PCs, servers and NAS boxes with one click or on a weekly schedule, from
      any network a Nexus machine is in.
    </td>
  </tr>
  <tr>
    <td valign="top">
      <img src="docs/assets/icons/users.svg" width="22" align="left">&nbsp;<b>Users and 2FA</b><br>
      Accounts for everyone in the house, with viewer, operator and admin roles, two-factor
      sign-in and an audit log of who changed what.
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

The sidebar is grouped by what you do: the overview and start page on top, then *Monitoring*
(monitors, alerts), *Tools* (databases, storage, backups, network map, Wake-on-LAN, Home Assistant) and your
machines. Admin pages fold into *Administration*; your account, look, language and sign-out sit
behind your name at the bottom. <kbd>Ctrl</kbd> <kbd>K</kbd> jumps anywhere.

Operators can optionally [import existing Homepage Docker labels](docs/homepage-import.md)
into the dashboard editor. Links are previewed before selection and never opened during import.

## Install

Nexus runs on Linux with systemd, on amd64, arm64 (Raspberry Pi 3, 4 and 5 with a 64-bit OS) and
armv7 (32-bit Raspberry Pi OS). The builds are static, so the distribution doesn't matter.

**1. The hub.** Pick the machine that is always on. It runs Nexus and serves the panel:

```sh
curl -fsSL https://github.com/Koopro/nexus/releases/latest/download/install.sh | sudo sh -s hub
```

It ends with the panel address and a one-time setup code. Open the address, enter the code and
create your admin account. A short guide takes you through the rest.

**2. Every other machine.** In the panel, go to **Add a machine**. It gives you one command with
a token already in it. Run it on the Pi or NAS and press **Connect**. The machine downloads Nexus
from your hub, so it doesn't need internet access.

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

## Databases

- **Overview:** Find PostgreSQL (SQL) and MongoDB (NoSQL) containers across your Docker machines.
  Filter by engine, search by name, stack or machine, and see Docker status and reported host
  ports. Open the corresponding container or stack from the list. This overview does not run
  database queries or test whether a reported port is reachable.
- **Create a database:** Choose **Databases → New database**, select the machine, then pick
  PostgreSQL or MongoDB. The same presets are available under **Docker → Stacks → New stack**.
  Each preset uses persistent Docker storage and a private network with no published host port.
  It generates the bootstrap password in the database volume; Nexus does not handle it.
- **Browse and edit records:** Open **Databases → Browse data** on a supported preset running on
  the hub. Open a PostgreSQL table to see columns and rows, or a MongoDB collection to inspect
  documents and their fields. Filter the current page and edit individual scalar fields. PostgreSQL
  editing requires a single-column primary key; MongoDB edits keep `_id` intact. If a field
  changed after it was loaded, Nexus rejects the save instead of overwriting it. The editor keeps
  the draft while you check the current value. Text fields do not need JSON quotes; booleans
  use a switch.

The record browser is **off by default**. Set `database_browser = true` in the hub's existing
`[features]` section of `nexus.toml`, then restart the hub. Sign in as a Nexus admin over HTTPS
(or from loopback) and connect with a separate, restricted database account, not the bootstrap
admin. Nexus does not persist the supplied password. The browser uses the clients already inside
the database images, with no extra Nexus service or published ports. It does not expose a SQL
console, MongoDB command shell, inserts, deletes, key edits or nested-field edits.

See [database setup, account permissions and limitations](docs/databases.md) for the full guide.

## Backup freshness and restore review

Set a maximum age per backup plan to flag overdue backups or plans without a recorded success.
An unreachable machine is shown as unknown. Freshness describes recorded runs, not archive
integrity or a successful test restore. When container shutdown is requested, Nexus fails the
operation rather than continuing without a verified stop. Before restoring, review the target
machine and destination paths and explicitly confirm. See the [backup and restore guide](docs/backups.md).

The optional [database restore drill](docs/restore-drill.md) tests a supported local PostgreSQL
or MongoDB volume in an isolated copy without touching the live database. It is off by default
and does not change backup freshness.

## Storage and change timeline

Open **Tools → Storage** to see available space across connected machines and flag
nearly full filesystems. An optional in-tab trend compares recent readings without background
recording. Docker disk usage is measured only on request, and the page does not delete data.
See the [storage guide](docs/storage.md).

Open a machine's **Timeline** to see the sequence of recorded alerts, container
updates and recent backup outcomes. Filter by time range and source, or switch to UTC
for comparison. Source retention can leave gaps; event order does not prove causation.

## Service passports and optional Docker tools

Open **Docker → Containers → Service info** to see a service's machine, stack, named volumes and
matching backup plans. Operators can add a short note and declare direct dependencies. The view
does not infer causes, verify archives or trigger actions. Optional service runbooks add plaintext
troubleshooting, reference links and a checklist with tab-local progress. See the [service passport guide](docs/service-passport.md).

Under **Docker → Stacks → New stack**, the optional visual configurator can assemble multiple
services, save a no-start draft, and show a change review before deploying a supported visual draft.
Compose YAML remains available. Optional Docker Hub discovery shows official and popular public
images, tags and reported platforms; selecting one fills the draft or pull field without pulling.
See [Compose setup, review limits and image discovery](docs/compose-workspace.md).

## Manual update review and diagnostic export

Before a manual Docker update, review the running containers that may be affected, explicitly
linked Docker monitors, and the last recorded backup for matching Docker volumes. Missing
evidence is labelled; switching an image back does not undo a database migration.
See the [update preflight guide](docs/update-preflight.md).

On a machine dashboard, **Diagnostic export** previews a small allowlisted JSON file and
downloads those exact bytes locally. It excludes hostnames, addresses, tokens, raw output
and account details. See [what is included](docs/diagnostic-summary.md).

An existing Jellyfin health monitor can optionally show on-demand playback counts (Direct Play,
Direct Stream and Transcoding) to hub administrators. Playback details and the separately configured
API key are never sent to the panel. See the [Jellyfin setup and limitations](docs/jellyfin.md).

## Light on purpose

Nexus itself runs as one process, with no database server, Node or Python required at runtime.
Database stacks run only if you create them. Measured on x86_64 Linux,
fresh installs with nothing configured:

| | Download | On disk | Memory, idle |
| --- | --- | --- | --- |
| **Nexus**, native | **8.7 MB** | **19 MB** | **12–14 MB** |
| **Nexus**, Docker image | **33 MB** | **105 MB** | **12 MB** |
| Portainer CE | 46 MB | 202 MB | 17 MB |
| Uptime Kuma 2 | 619 MB | 2.5 GB | 108 MB |
| Homarr 1.x | 219 MB | not measured | not measured |

The panel's first load is 240 KB. CI fails any change that makes the binary, the panel or the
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
VPN such as Tailscale or WireGuard, and don't forward its port to the internet. Host shell and
reboot stay off until you turn them on. Sign-in supports two-factor codes and is rate-limited,
the panel only accepts changes from its own origin and runs under a strict
Content-Security-Policy, and updates are only installed when their signature checks out. Details
and every setting are in [docs/configuration.md](docs/configuration.md).

## Documentation

| | |
| --- | --- |
| [Configuration and security](docs/configuration.md) | every setting in `nexus.toml`, hardening |
| [Users, roles and 2FA](docs/users.md) | accounts, roles, two-factor sign-in, audit log |
| [Docker](docs/docker.md) | stacks, images, networks, moving off Portainer, live stack logs |
| [Compose workspace](docs/compose-workspace.md) | optional visual drafts, scoped review, read-only live comparison and image discovery |
| [Service passports](docs/service-passport.md) | direct service dependencies, volume backup plans, operator notes and optional runbooks |
| [Databases](docs/databases.md) | private PostgreSQL and MongoDB stacks, inventory, browsing and record editing |
| [Container updates](docs/updates.md) | update policies, schedules, rollback |
| [Manual update review](docs/update-preflight.md) | affected containers, backup and monitor evidence |
| [Diagnostic export](docs/diagnostic-summary.md) | exact local preview and redacted download |
| [Jellyfin](docs/jellyfin.md) | optional on-demand aggregate playback counts |
| [Cronjob checks](docs/cron-checks.md) | optional authenticated completion signals and late-job alerts |
| [Uptime monitoring](docs/monitoring.md) | checks, notifications, maintenance, status pages |
| [Device alerts](docs/alerts.md) | CPU, memory, disk, temperature, offline rules |
| [Storage](docs/storage.md) | machine filesystems, disk pressure and on-demand Docker usage |
| [Backups](docs/backups.md) | plans, destinations, backup freshness, volume coverage, and a review before restoring |
| [Home Assistant](docs/homeassistant.md) | what works with and without a token |
| [Wake-on-LAN](docs/wake-on-lan.md) | devices, schedules, waking across networks |
| [Network map](docs/network-map.md) | how devices and switch ports are found |
| [Updating Nexus](docs/updating.md) | self-update, signing releases |
| [API](docs/api.md) | HTTP and WebSocket routes |
| [Building and developing](docs/development.md) | build from source, cross-compile, releases |
| [Translations](docs/i18n.md) | adding a language or texts |

Contributions are welcome; the house rules are in [CONTRIBUTING.md](CONTRIBUTING.md).

## Roadmap

See the [feature backlog](docs/roadmap.md) for ideas, first-pass UI and behavior, and the next
release gate. Entries there are proposals, not shipped features.

Longer-term directions also include Plex and a scoped plugin model.

## Built with

[Rust](https://www.rust-lang.org) with axum, tokio, bollard and sysinfo for the agent.
[Nuxt 4](https://nuxt.com) and [Nuxt UI](https://ui.nuxt.com) for the panel.
Icons from [Lucide](https://lucide.dev), app icons from
[dashboard-icons](https://github.com/homarr-labs/dashboard-icons).

Nexus is released under the [MIT license](LICENSE).

The first, never-released Nexus prototype (TypeScript, Next.js and PostgreSQL) was archived.
The current project is maintained on `main` and `dev`.
