# Changelog

## 1.0.0-alpha.7 (2026-12-23)

- **Apps in one click:** the new *Apps* page installs Jellyfin, Immich, Nextcloud, Home Assistant,
  Paperless-ngx, Audiobookshelf, Navidrome, FreshRSS, Stirling PDF and a Minecraft server. It asks
  a question or two in plain words, finds a free port, makes strong passwords and says when the app
  is ready to open. Immich and Minecraft are not yet tested all the way to a running app.
- **Setup without IP addresses:** the installer offers to install Docker, ends with a link that
  already contains the setup code, and the panel answers to `http://nexus.local:8790`
  (`panel.local_name` changes the name or turns it off).
- **Add a machine with one command:** run it on the other machine and it appears in the panel by
  itself. No name or address to type.
- **Remote access:** a new page connects your own devices through Tailscale, a private encrypted
  network, so you can open Nexus and your apps from work or on the road. One button and a sign-in,
  no router ports.
- **Rented servers:** *Add a machine* has a command for servers outside your home. There, Nexus and
  the apps you install can be reached by your own devices only. The installer offers the same when
  the hub itself has a public address, and `sudo nexusctl private` does it later.
- **Simple view:** choose it during setup or in the menu behind your name. It shows only the pages
  you need day to day and explains problems and what to do in plain words.
- **Disk health:** *Storage → Health* shows the SMART values of every drive, software RAID and ZFS
  pools in plain words, and a new alert reports a drive that starts to fail. Sleeping disks are not
  woken. SMART needs `smartmontools` on the machine.
- **History:** a machine's charts go back 24 hours, 7 days or 30 days, with averages and peaks. The
  storage page shows how each disk fills up and when it will be full. All of it takes about 270 KB
  per machine and survives a restart. It replaces the *Storage trend* that only watched while the
  page was open.
- **Messages on your phone:** turn them on under *Account* and alerts reach the phone or browser
  while Nexus is closed, without an extra app or account. They are encrypted for that one device.
  Browsers allow this only over https; docs/monitoring.md shows how to get it with Tailscale.
- **Messages in German or English:** alerts, the weekly report and backup and update notices follow
  one language setting under *Monitors → Notifications*.
- **API keys:** scripts and other dashboards get their own key that can look, or also start and stop
  things, and that ends by itself. A machine's token, which can do everything, is no longer needed
  for that.
- **Import from Uptime Kuma:** reads the backup file of version 1 or the metrics page of version 2,
  shows what it found and adds what you pick. It lists what it can't take over.
- **System services:** see which systemd services run on a machine, get an alert when one fails and
  restart it. Off until `services = true` in that machine's `nexus.toml`.
- **Clean shutdown in a power cut:** Nexus reads a battery (UPS) from a NUT server, such as the one
  in a Synology or QNAP, and shuts your machines down in the order you choose, the hub last. It
  stops when the power comes back. Losing contact with the UPS never shuts anything down.
- **Stacks from Git:** read a stack's compose file from a repository, look at what changed, then
  save and deploy as usual. Nothing deploys on its own and local edits are never replaced silently.
- **Security check for images:** one click looks for known security holes with Trivy, says what a
  newer version fixes and whether the system inside the image still gets updates. The first check
  needs 2 to 4 GB of disk space.
- Existing hubs add the two new alert rules (*Disk health*, *System service failed*) by hand under
  *Alerts*.
- The program is smaller in spite of all this: less used parts are built for size instead of speed.
  The panel's icons and fonts take less space too.
- Fixed: *What's new* on the Nexus updates page shows the release notes with their formatting
  (headings, lists, bold, code, links) instead of raw Markdown. HTML in the notes stays plain
  text, images are not loaded and only https links can be clicked.

## 1.0.0-alpha.6 (2026-12-22)

- **Encrypted backups:** a backup plan can protect its archives with a passphrase before they leave
  the machine. Archives use the open age format (`.tar.gz.age`), so `age -d` opens them without
  Nexus. A wrong passphrase or a changed file is refused before a restore writes anything. A lost
  passphrase means a lost backup.
- **More official plugins, outside the binary:** Sonarr, Radarr, Immich and Paperless-ngx load from
  the release on GitHub when an admin installs them. The installing machine checks the signature
  with its own key and refuses changed, unsigned or outdated lists. Immich and Paperless-ngx are
  not yet tested with a running server.
- **Plugins on the start page and in alerts:** packages can name a few key values (`summary`). A new
  *Plugin* widget shows them, and a new alert rule reports problems such as "Jellyfin needs a
  restart". Home Assistant and Jellyfin offer an update to 1.1.0 for this.
- **New alerts:** a container that keeps restarting, and a new device on the network. Existing hubs
  add the rules by hand under *Alerts*.
- **Weekly report:** one message with outages, alerts, failed backups and waiting updates.
- **On the phone:** "Add to Home Screen" gives Nexus its own icon and opens it full screen.
- **Ctrl+K does more:** restart, start or stop containers, run backups and open monitors.
- `RUST_LOG` takes targets and levels (`info,nexus=debug`); span and field filters are gone, which
  makes the binary about 370 KB smaller.

## 1.0.0-alpha.5 (2026-12-22)

- **Plugins:** use other apps from Nexus without opening their own dashboards. A plugin is a
  package of plain JSON that lists the pages, buttons and settings it offers as requests to the
  app's API; it holds no code. Admins review every action and settings form (with the exact
  request) before installing, can turn single ones off or make them admin-only, and connect the
  app with its address and token. Operators press *changes* buttons, admins the rest; viewers
  look. Requests go only to the connected address (pinned, no redirects, LAN stays LAN), tokens
  stay on the machine that talks to the app and never reach a browser. Packages from a file are
  marked *not checked*; a package changed on disk stays off. See docs/plugins.md, including how
  to write one.
- **Jellyfin plugin:** server status and streams by method, devices playing (without titles or
  user names) with stop and send a message, libraries with "scan all", scheduled tasks with
  "run now", users, restart, and the general and transcoding settings as forms with a review of
  the change. Replaces the playback card: `jellyfin-health.toml` becomes a read-only connection
  on the first start.
- **Home Assistant plugin:** status, update entities with install and "back up and install",
  backups with "back up now", lights, switches, fans and helpers to toggle, automations,
  scripts and scenes to run, sensors, the log and the core settings (name, location, region)
  as a form. Replaces the built-in Home Assistant page: every instance with a token becomes a
  connection of the plugin on the first start. Containers, image updates and network discovery
  of Home Assistant stay where they already were (Docker, Updates, Network map).
- **Writing plugins:** besides HTTP requests, packages can use Home Assistant's WebSocket API
  (`protocol`, `ws:` reads, `WS` requests, forms that send only the changed fields) and show
  the end of a log (`log` block).
- The old settings files that moved into plugins (`*.migrated`) stay out of the Nexus settings
  backup.
- The `homeassistant` setting under `[features]` is no longer used (still accepted).

## 1.0.0-alpha.4 (2026-12-22)

Everything below is optional and off the main path: nothing changes for a machine until you use it.

- **Databases:** private PostgreSQL and MongoDB stacks with a generated admin credential, a
  fleet-wide database list, an opt-in record browser with single-field edits, and an opt-in
  restore drill that tests a volume backup in an isolated copy.
- **Backups:** flag backups that are overdue, see which Docker volumes are covered, review the
  target before a restore, and fail instead of copying when a container stop can't be confirmed.
- **Storage and timeline:** a storage page with disk pressure across all machines, and a change
  timeline per machine built from alerts, updates and backups.
- **Services:** a service passport (machine, stack, volumes, backup plans, dependencies, a note)
  and optional runbooks with a checklist.
- **Docker and Compose:** a visual Compose builder with a change review, a comparison of a saved
  stack with what is running, live logs for selected containers, Docker Hub image search, and a
  review of affected containers, monitors and backups before a manual update.
- **Monitoring and alerts:** Cronjob check-ins, quick maintenance that only mutes notifications,
  grouped alerts, saved alert views, acknowledging an incident, a preset to watch the hub from a
  second hub, and optional Jellyfin playback counts.
- **Start page:** import shortcuts from existing Homepage Docker labels.
- **Nexus updates:** hold single machines back from a fleet rollout; rollback now restores the
  whole native package (binary, panel, install bundle and installer); a redacted diagnostic
  export per machine.
- **Panel polish:** databases and storage open with a plain verdict ("2 filesystems are almost
  full") instead of counters, backup coverage loads on its own, cron checks have hourly, daily and
  weekly presets, and the tabs of a machine scroll to the open one on phones. Container status
  text is translated, hints and timestamps have more contrast, and German says "Gerät" everywhere.
- A disk at 90% now counts as a problem on the overview too, as it already did on the storage page.
- Fixed: the terminal's Disconnect button was black on black in light mode; buttons, weekdays and
  the user list ran out of the screen on phones; a machine with Docker switched off was reported
  as "Docker status unavailable".
- Fixed: Update failed with "the release has no SHA256SUMS" when the hub checked while a
  release was still being built. The page now says the release is being built, the hub checks
  again after ten minutes, Update checks once more before it starts, and *Check now* is always
  shown.
- Fixed: two schedule helpers in the panel were defined twice (build warning).

What went into it on the `dev` branch, newest first. These builds were numbered 1.0.0-alpha.4
to alpha.14 during development and were never released; the first public release with them is
1.0.0-alpha.4.

### Development build 11 (2026-12-20)

- Use quick notification-only maintenance while retaining real uptime history.
- Optionally group linked device alerts, save browser-local alert views, and acknowledge an active incident without muting it.
- Add optional service runbooks with a tab-local checklist and manual reference links.
- Review exact Docker volume backup evidence on demand and observe an in-tab storage trend without extra polling.
- Hold individual machines out of Nexus fleet rollouts and keep skipped nodes visible during review.
- Compare supported saved Compose plans with running containers, and follow bounded logs for selected containers in a stack.
- Import selected Homepage label shortcuts without link or favicon requests, and monitor private Cronjob completion signals.

### Development build 10 (2026-12-19)

- Roll back the native Nexus binary, panel, served install bundle and local installer together.

### Development build 9 (2026-12-19)

- Add an optional isolated restore drill for supported local PostgreSQL and MongoDB volume backups.

### Development build 8 (2026-12-19)

- Preview affected containers, known volume backup records and Docker monitor state before manual container updates.
- Edit text or boolean database fields directly and preserve the draft when a value changes concurrently.
- Preview and download a local, redacted Nexus machine diagnostic summary.
- Optionally show on-demand, administrator-only Jellyfin playback counts alongside an existing health monitor.
- Show a service passport with explicitly declared dependencies, exact named-volume backup matches and an optional operator note.
- Add optional visual Compose drafts and a limited review for their changes, plus on-demand Docker Hub image discovery.

### Development build 7 (2026-12-19)

- Add a fleet-wide storage view with filesystem pressure and on-demand Docker usage.
- Add a bounded machine change timeline reusing the existing alert, update and backup histories.

### Development build 6 (2026-12-19)

- Fail backups and restores before copying when a requested Docker stop cannot be confirmed; restart containers already stopped and report failures.
- Add an optional independent Nexus hub monitor preset using existing Uptime checks and notifications.

### Development build 5 (2026-12-19)

- Add an optional local record browser for PostgreSQL and MongoDB presets, with bounded reads and scoped single-field edits without storing credentials.

### Development build 4 (2026-12-19)

- Add a Databases page with a fleet-wide PostgreSQL and MongoDB inventory, Docker status and host-port visibility, plus a shortcut to private stack templates.

### Development build 3 (2026-12-19)

- Offer private PostgreSQL and MongoDB stacks with persistent data and a generated admin credential.

### Development build 2 (2026-12-19)

- Optionally flag backups whose last recorded success is too old or unknown, without polling archives or changing backup schedules.

### Development build 1 (2026-12-19)

- Review the target machine and destinations before starting a restore, and explicitly confirm even when restoring to another location.
- Report failure if Nexus settings cannot be restored; validate and privately stage the configuration before writing Nexus data.

## 1.0.0-alpha.3 (2026-12-18)

- The sidebar is sorted by what you do instead of when a feature was added: *Overview* and
  *Dashboard* on top, then *Monitoring* (monitors, alerts), *Tools* (backups, network map,
  Wake-on-LAN, Home Assistant) and *Machines* with a + to add one. Admin pages (users, audit log,
  Nexus updates, managing machines) fold into one *Administration* entry that opens by itself
  when you are on one of them or a Nexus update is waiting. The setup guide leaves the sidebar
  once it is done.
- Account, Personalize, language and sign-out moved into a menu behind your name at the bottom
  of the sidebar. Overview and Dashboard got icons you can tell apart.
## 1.0.0-alpha.2 (2026-12-18)

- Fixed: the dashboard and adding widgets failed with "crypto.randomUUID is not a function"
  when the panel was opened over plain http on the LAN (that function only exists on HTTPS and
  localhost).

## 1.0.0-alpha.1 (2026-12-18)

First public release. A small Rust program on every machine and a Nuxt web panel on one of them:

- Live stats for every machine, an overview that puts problems first, and device alerts for CPU,
  memory, disks, temperature, offline machines and containers.
- Docker: containers, logs, consoles, Compose stacks, images, volumes and networks, automatic
  container updates with rollback.
- Uptime monitors with notifications, maintenance windows and public status pages.
- A start page with app tiles, bookmarks and widgets.
- Network map, Wake-on-LAN, Home Assistant, scheduled backups with restore.
- User accounts with roles, two-factor sign-in and an audit log.
- One-command install, static builds for amd64, arm64 and armv7, and signed self-updates from
  the hub to every machine.
- Fixed: Nexus no longer exits on systems without CA certificates.

What went into it while it was being built, newest first:

### Pre-release build 4 (2026-12-18)

- Nexus updates itself: the hub looks for new releases, the sidebar shows *New*, and one button
  updates every linked machine and then the hub. Releases are signed (minisign); every machine
  checks the signature and checksum with its own built-in key, refuses older versions, tests the
  new binary before swapping it in, and goes back to the old one by itself if the new one keeps
  failing. Machines without internet are updated through the hub, and nobody is signed out. See
  docs/updating.md.

### Pre-release build 3 (2026-12-17)

- Smaller and lighter: the binary went from 24.1 MB to 14.8 MB (size-optimized build with full
  LTO, same request throughput in tests; API responses are gzip-compressed at runtime, the panel
  stays pre-compressed with brotli). The Docker image is based on plain Alpine and carries only
  Docker Compose instead of the whole Docker CLI. The release image now includes Compose and the
  SMB/NFS helpers too, so stacks and share backups work there. The static builds idle at about
  12 MB instead of 25 MB (mimalloc commits memory lazily, set in the systemd unit and images).
- Size budgets: `scripts/size-check.sh` and a CI job fail when the binary, the panel's first
  load, the whole panel or the hub's idle memory grows past `scripts/size-budget.env`. The README
  compares Nexus with Portainer, Uptime Kuma and Homarr.
- Every feature now bumps the version and updates CHANGELOG and README: `scripts/bump-version.sh`
  does the version, `scripts/check-release.sh` (in CI) checks it. Working rules in CONTRIBUTING.md.
- Several users and two-factor sign-in:
  - Accounts with roles: viewer (looks), operator (runs containers, stacks, monitors, consoles,
    reboots) and admin (also users, machines, credentials, host shell, audit log). The hub checks
    the role on every request, also for requests it forwards to other machines.
  - Two-factor sign-in with any authenticator app (TOTP, QR code), ten one-time recovery codes,
    codes work only once.
  - Account page: change password, turn 2FA on or off, new recovery codes, see and end sessions.
  - Users page for admins: add, change role, disable, set a new password, turn off someone's 2FA,
    sign someone out everywhere, delete. Nexus always keeps one admin who can sign in.
  - Audit log of sign-ins, account changes, terminals opened and every change made in the panel
    (`data_dir/audit.jsonl`, last 5,000 entries).
  - The old panel password becomes the account `admin` on the first start, nothing else to do.
    First-run setup asks for a user name too. `nexus reset-password <user>` if you are locked out.
- Automatic container updates, so Watchtower is no longer needed: per machine a weekly schedule,
  a policy per container and stack (update automatically, only notify, off; also by the label
  `nexus.autoupdate`), compose services updated through their stack, a check that updated
  containers stay up and healthy with automatic rollback (that version is then held back),
  removal of old images, a history, and notifications through the monitoring channels. See
  docs/updates.md.
- Easier install:
  - Adding a machine is one command from the panel: `curl http://HUB:8790/install.sh | sudo ... sh -s agent`.
    The hub hands out the installer and its builds, so the machine needs no internet, no source
    copy and no Rust. For a CPU type the hub has no build for, the machine builds from source the
    hub hands out.
  - Static release builds for amd64, arm64 and armv7 (musl, mimalloc) that run on any Linux, a
    release workflow that publishes them with checksums and a multi-arch image on ghcr.io, and
    `scripts/package.sh` to make them locally.
  - The installer stays as `nexusctl`: `update`, `uninstall [--purge]`, `status`, `setup-code`,
    `logs`. It checks downloads against SHA256SUMS, swaps files atomically, waits until the
    service answers and shows the log if it doesn't.
  - New `nexus init hub|agent` writes a first nexus.toml with safe defaults.
  - Docker: `docker compose up -d` works without a nexus.toml (written into the data volume on
    first start); `NEXUS_ROLE=agent` runs an agent.
  - Nexus no longer refuses to start on systems without CA certificates.
  - The "Add a machine" dialog is in English and German.
- Uptime monitoring, so Uptime Kuma is no longer needed: HTTP(S) and keyword checks, TCP ports,
  ping, DNS records (any resolver, optional expected answer) and Docker containers on any machine
  (running and healthy). Retries before "down", 30 days of history with uptime and response-time
  charts, TLS certificate expiry warnings, alerts to ntfy, Discord, Telegram, Gotify, email
  (SMTP) and webhooks (secrets never go back to the browser), one-off and weekly maintenance
  windows, and public status pages at `/status/<name>` that show only names, states and uptime.
  Runs on the hub; see docs/monitoring.md.
- Start dashboard (`/dashboard`) to replace Homarr: app tiles with icons from the dashboard-icons
  set (or any image URL, or the site's favicon) and a status light, bookmarks, health, machine
  and container widgets, clock with time zone, web search and notes. Drag tiles to reorder, pick
  a size per tile, and add apps in one go from running containers with published ports. Saved on
  the hub, so every browser sees the same board; icons are cached on the hub.
- Personalize page: accent color, gray tone, corner radius and start page (overview or
  dashboard) for the whole hub; language and light/dark per browser.
- The panel speaks English and German (language menu in the sidebar, on sign-in and in setup;
  first visit follows the browser). See docs/i18n.md for adding texts.
- Security hardening:
  - Changes and console/shell WebSockets made with a session cookie must come from the panel's
    own origin. Before, any other web app on the same IP or domain (another port, a container)
    could act with a signed-in user's cookie and open a root console (CSRF / cross-site
    WebSocket hijacking). Bearer-token callers are unaffected.
  - Login: five wrong passwords lock that address out for 15 minutes; password checks run off
    the async threads and at most two at a time.
  - Strict Content-Security-Policy for the panel (inline scripts allowed only by hash), and API
    answers, including those proxied from other nodes, are sandboxed so a compromised node
    cannot run script in the hub's origin. Plus nosniff, frame-deny and no-referrer headers.
  - New `allow_from` (top of nexus.toml): only these addresses or networks may connect.
  - The hub proxy only forwards plain path segments (no encoded `../`).
  - The session cookie is marked Secure automatically behind an HTTPS proxy
    (`X-Forwarded-Proto: https`). New `panel.allowed_origins` for `pnpm dev`.
- First-run setup: a new hub no longer needs a password hash in nexus.toml. The panel asks for a
  one-time setup code (printed by the installer, in the log and in `data_dir/setup-code`) and the
  new password, then a setup guide explains hub and agents, adds machines with ready-made install
  commands that already carry a token the panel generated (`NEXUS_AGENT_TOKEN`), starts a network
  scan and shows a security check. An overview checklist stays until the guide is finished.
- Copy buttons now also work when the panel is opened over plain http.
- Network map: every node discovers the devices on its LAN (ARP sweep, TCP probes, mDNS, reverse
  DNS, NetBIOS, SNMP) and the panel draws them as an interactive tree with pan, zoom and drag.
  Managed switches reveal which port each device is on (forwarding tables and LLDP). New and
  offline devices are highlighted, and found Nexus agents can be added as machines in one click.
  Configure under `[discovery]` in nexus.toml.
- Container stats answer in about 5 ms instead of 1 to 2 s (Docker one-shot mode, CPU usage
  computed from the previous reading).
- The container list is cached for 1.5 s and shared by all pollers; container actions clear it.
- API responses are compressed; the panel ships pre-compressed (.br/.gz) and hashed assets are
  cached by the browser for a year. First load of the panel drops from about 750 KB to 175 KB.
- `/api/v1/system/history?since=<unix time>` returns only newer points; the node page fetches
  the full history once and then only the new points.
- The overview poller no longer asks for a machine's stats while its node page already does.

### Pre-release build 1

Rewrite in Rust and Nuxt. Nexus now controls machines instead of only observing them.

- Rust agent: live host stats, Docker container control, log streaming, interactive container
  consoles, optional host shell and power control.
- Hub mode: one panel controls several machines (server, Raspberry Pi, NAS) through a proxy that
  keeps each node's token server-side.
- Nuxt 4 + Nuxt UI panel with overview, node dashboards, containers, xterm.js terminals and node
  management.
- systemd install script, Docker image and CI for amd64 and arm64.

The earlier TypeScript version (never released) is on branch `legacy-ts`.
