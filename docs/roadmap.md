# Nexus feature backlog

A working list for discussing features, not a release commitment. **Draft** means the first
version is sketched below. It does not mean it is approved for development. Add more ideas at
the bottom, compare them, then pick one to design and test.

## Product rule: optional, not a required workflow

Nexus must still work with the existing screens, tools and permissions. New features are
independent additions: do not make an onboarding step, extra service, registry connection,
data scan or background check mandatory. Setup for anything that needs extra access or
ongoing work is explicit opt-in. Read-only conveniences can be skipped.

For Docker, keep the direct paths: type an image name without opening discovery, edit
Compose YAML without opening the visual editor, and use existing stack actions without
setting up a service passport or heartbeat. Search, visual editing and previews should be
discoverable, but not a chain of required screens. This does not bypass permission checks,
backup fail-closed behavior or safeguards for actions that explicitly change data or expose
services.

## Before the next release

**G0 · Confirm requested container shutdown before making or restoring a volume backup.**
If Nexus cannot discover or stop the relevant containers, it must stop the job before creating
the archive or writing restored data. Attempt to restart containers already stopped by that
job and report restart failures separately. A failed stop must not advance backup freshness.
Prove the happy path and failure cases with synthetic PostgreSQL and MongoDB data on isolated
Docker, including a restore to a fresh volume. This reliability gate was implemented in
Alpha 9 and [verified with both database presets](https://github.com/Koopro/nexus/actions/runs/50493727434).
The optional product-level restore drill (N02) is a separate, manual product feature.

## Feature shortlist

| ID | Idea | What it helps answer | Status |
| --- | --- | --- | --- |
| N01 | Change timeline | What changed just before this went down? | Implemented · bounded first pass |
| N02 | [Restore drill](restore-drill.md) | Can I actually recover from this backup? | Pilot · local database presets |
| N03 | [Storage overview](storage.md) | Where am I running out of space? | Implemented · history and disk health came with N27 and N28 |
| N04 | Update preflight | What might be affected before I update? | Implemented · manual Docker update review |
| N05 | Service dependencies | What else depends on this machine or service? | Implemented · direct manual links |
| N06 | Database editor polish | Can I edit a value without thinking about JSON syntax? | Implemented · typed fields and conflict review |
| N07 | Jellyfin health card | Is Jellyfin up, and is transcoding adding load? | Implemented · optional admin-only playback counts |
| N08 | Redacted support export | What can I safely send when something breaks? | Implemented · local allowlisted export |
| N09 | Service passport | Where does this service run, and how do I recover it? | Implemented · service info tab |
| N10 | Compose change review | What will the new Compose config actually change? | Pilot · supported visual draft changes |
| N11 | Independent Nexus heartbeat | Who notices when the hub itself goes offline? | Pilot · opt-in monitor preset |
| N12 | Visual Compose configurator | Can I configure and start a real stack without writing YAML from scratch? | Implemented · initial visual draft builder |
| N13 | Image discovery | Which Docker Hub image should I use for this service? | Implemented · optional public Hub metadata |
| N14 | Quick notification-only maintenance | Can I restart a machine without silencing its checks? | Implemented · mutes notifications only |
| N15 | Grouped incident view | Which container alerts belong with a reported host outage? | Implemented · explicit links only |
| N16 | Service runbooks | What do I check first during a service outage? | Implemented · manual checklist |
| N17 | Backup coverage | Which Docker volumes have no matching plan or recorded successful run? | Implemented · on-demand check |
| N18 | Saved views | Can I return to a filtered view in one click? | Implemented · Alerts page, browser-local |
| N19 | Node rollout hold | Which Nexus machines should the next fleet update skip? | Implemented · enforced at rollout |
| N20 | Storage usage trend | Which filesystem is filling fastest? | Replaced by the history of N28 |
| N21 | Compare saved Compose vs. live | Is my running stack different from its saved plan? | Implemented · supported plans only |
| N22 | Acknowledge active alerts | Is someone already handling this incident? | Implemented · until recovery or hub restart |
| N23 | Stack live logs | Where did this multi-container problem first appear? | Implemented · selected containers |
| N24 | Homepage label import | Can I reuse my app shortcuts instead of entering them again? | Implemented · manual import |
| N25 | Cronjob check-in | Did this scheduled script finish, fail, or never run? | Implemented · opt-in check-ins |
| N26 | Encrypted backups | Can someone with access to my NAS read my passwords? | Implemented · optional |
| N27 | Disk health | Which disk is about to fail? | Implemented · SMART, RAID and ZFS |
| N28 | Metrics history | What did this machine look like last week? | Implemented · 30 days in 270 KB |
| N29 | Uptime Kuma import | Can I move my monitors without retyping them? | Implemented · version 1 backup, version 2 metrics |
| N30 | Scoped API keys | Can a script read Nexus without getting full control? | Implemented · viewer and operator |
| N31 | systemd services | Which service outside Docker has crashed? | Implemented · opt-in per machine |
| N32 | UPS shutdown | Do my machines shut down cleanly in a power cut? | Implemented · through a NUT server |
| N33 | Stacks from Git | Can my Compose files live in a repository? | Implemented · on request only |
| N34 | Image vulnerability check | Does this image have known security holes? | Implemented · Trivy on demand |
| N35 | Phone push | Does my phone tell me about an alert while Nexus is closed? | Implemented · needs https |
| N36 | Desktop app | Can I see the state of my servers without opening a browser? | Draft |

## First-pass designs

### N01 · Change timeline

- **Screen:** Machines → machine name → **Timeline** (German: **Zeitachse**). The
  read-only list uses a rolling 24-hour or seven-day window and a category filter.
  Switch between browser time and UTC without changing event order.
- **Sources:** Device alert and recovery events from the hub (up to 100 across the
  fleet), recorded container update outcomes from this node (up to 300), and only
  the latest completed backup per plan on this node. Use the row links to open the
  original alert, update, or backup history. Unassociated uptime monitors, manual
  container actions, audit entries, raw diagnostic strings and secrets are not
  included. The original viewer-safe GET routes keep their existing permissions;
  no role gains access to the audit log.
- **Limits:** At most 100 results per selection. Missing sources produce a warning,
  not a fabricated all-clear. Source retention can leave gaps even when all reads
  succeed. Order uses the reported Unix timestamps, not the formatted clock;
  timestamps in the future are omitted and clock drift is not corrected. Sequence
  does not imply causation. The page loads on entry or manual refresh, with no
  additional background polling, collector or stored data.

### N02 · Restore drill

- **Screen:** On a backup archive, **Run restore drill** starts a review showing the archive,
  isolated target, expected extra disk use where available and what will be verified. Show
  separate results: **Restored**, **Database login and sample record verified**, or **Not verified**.
- **Behavior:** An admin starts it manually. Restore to a new run-owned volume, never to the
  original. Verify on a private test network with no published ports. Show the result and offer
  cleanup of drill-owned resources only; never treat an unfinished drill as successful.
- **Not in v1:** Scheduled drills, arbitrary production cutover or deleting original backups.
- **Done when:** Both database presets recover synthetic data into fresh volumes, and a failed
  drill leaves the original volume and its running service unchanged.

### N03 · Storage overview

- **Screen:** A **Storage** page with disks and mount points grouped by machine, current use
  and free space, plus a separate Docker usage view. Mark older readings with their age.
- **Behavior:** Start from host snapshots and the existing Docker disk-usage view. Query backup
  destination space only on demand through the existing connection check. If a number cannot be
  collected or compared safely, label it unavailable rather than showing zero.
- **Not in v1:** Automatic deletion, filesystem scans, per-volume growth guesses or SMART.
  Short bounded history and optional SMART support are separate decisions.
- **Done when:** A full disk is easy to find, and an unavailable machine or backup target
  cannot show a reassuring stale number as current.

### N04 · Update preflight

- **Screen:** Before applying an update, show what will restart, old/new versions, associated
  monitor status and last backup where there is an explicit match.
- **Behavior:** Summarize known facts with clear unknowns; use the existing update action and
  permissions. Separate image rollback from data recovery: a database migration may not roll back.
- **Not in v1:** Automatic downtime planning, automatic database rollback or new update workers.
- **Done when:** A multi-service stack clearly identifies the targets and a missing backup is
  flagged instead of being silently treated as safe.

### N05 · Service dependencies

- **Screen:** On a service card, show direct **Depends on** and **Used by** lists, with links
  to machines, containers or monitors. Start with a list, not a second network map.
- **Behavior:** Links are declared manually. Reuse existing health states and distinguish
  **dependency down** from **cause confirmed**. Hide targets the viewer cannot access.
- **Not in v1:** Traffic sniffing, automatic discovery of dependencies or cascade restarts.
- **Done when:** A stopped database is visible from its app card without implying every app
  failure was caused by the database.

### N06 · Database editor polish

- **Screen:** Plain text input for strings, a toggle for booleans and the existing JSON mode
  where it is useful. On conflict, show **Reload current value** without losing the draft.
- **Behavior:** Keep the existing single-field save and compare the old value before writing.
  Keep search labeled **Filter this page** until there is server-side filtering.
- **Not in v1:** Free queries, multi-row writes, deletes, nested edits or wider credentials.
- **Done when:** A phone user can edit text without quotes; a second editor keeps their draft
  and sees the newer database value before choosing whether to retry.

### N07 · Jellyfin health card

- **Screen:** An optional service card with availability, active stream count and
  direct-play/transcode counts. Leave media titles and usernames out of the default card.
- **Behavior:** Reuse the normal service check for reachability. If configured, fetch only the
  aggregate playback data from a trusted local Jellyfin instance; start with on-demand reads.
  Show unavailable metrics explicitly. Keep credentials server-side if authentication is needed.
- **Not in v1:** User activity history, remote account management or another media service.
- **Done when:** A synthetic direct-play session and a transcode are distinguished; the card
  still gives an honest availability status when playback statistics cannot be read.

### N08 · Redacted support export

- **Screen:** **Export diagnostic summary** on a machine, with an exact preview of included
  sections and an optional download. Nothing is sent on the user's behalf.
- **Behavior:** Build the report from an allowlist: versions, enabled features and coarse status.
  Exclude credentials, environment variables, raw command output and private identifiers
  by default; verify the exact exported bytes. Keep existing role restrictions.
- **Not in v1:** Uploading logs, collecting packet captures or sending a report automatically.
- **Done when:** Synthetic secrets and private identifiers placed in source data cannot appear
  in the default report; the displayed preview matches the download.

### N09 · Service passport

- **Screen:** A **Service info** section on a stack/service: machine, links, related volumes,
  confirmed backup plans, and a short operator note such as “Check the media mount after a move.”
- **Behavior:** Reuse existing container/volume information and allow manual links. Match
  backup plans only when the protected volume is explicitly included; a stack-file backup
  does not imply the application's volume is protected. Respect the viewer's access.
- **Not in v1:** Credentials, editable secrets, automatic recovery scripts or inferred coverage.
- **Done when:** Jellyfin can show its host, media volume and backup coverage, with an explicit
  **Not linked** state rather than a false confirmation.

### N10 · Compose change review

- **Screen:** A small summary while editing and a separate review before deploy. Use concrete
  changes such as **New host binding: 8080 → 80**, **Named volume changes** or
  **Container now requests privileged mode**. Do not equate any host binding with Internet exposure.
- **Behavior:** Compare the saved and proposed Compose models after normal config resolution.
  Show image/tag changes, network modes, port bindings, mounts and security-sensitive settings
  in addition to the YAML diff. Do not return or log resolved secret values. If the running
  state cannot be compared or custom YAML cannot be interpreted, label that explicitly.
  Keep saving a draft separate from approval to deploy; require explicit review for risky changes.
- **Not in v1:** Automatic rollback, volume deletion, viewing resolved secrets or claiming a
  static diff proves the app will start.
- **Done when:** A port added by an environment variable is visible before deploy, a changed
  volume is called out, and passwords are absent from review/API output and logs.

### N11 · Independent Nexus heartbeat

- **Screen:** On the second hub, an optional **Watch another Nexus hub** preset in Add monitor. The resulting monitor shows the last check, interval and history; the existing channel test sends a test notification without restarting a hub.
- **Behavior:** An existing independent Nexus hub makes a minimal pull check over a private LAN or VPN, using the existing HTTP monitor and notification channel. Three consecutive failures by default trigger one outage notification; the next success triggers one recovery notification. Sharing a host, power or network may take both offline.
- **Not in v1:** A proprietary relay, public admin endpoint, remote restart or actions that change network settings automatically.
- **Done when:** A disposable hub can be stopped and restarted and the independent receiver reports exactly one outage and one recovery. See [the setup and smoke test](monitoring.md#watch-a-nexus-hub-from-a-second-hub).

### N12 · Visual Compose configurator

- **Screen:** **Docker → Stacks → New stack → Visual setup**. Choose the node and name, add
  one or more services, set images and tags, environment variables, ports, named volumes and
  service-to-service networks. Keep a generated `compose.yaml` preview visible. A YAML mode
  stays available for advanced stacks. [Dockge](https://github.com/louislam/dockge) is the
  reference for the stack-first workflow, not a feature-by-feature target.
- **Behavior:** Use Nexus's existing Compose runner and roles for validation, save as draft,
  start, stop and logs. A draft does not pull or start anything. Generated services have no
  published host ports or privileged mode by default. Review the resolved plan (N10), then
  choose **Start stack**. Preserve existing volumes and don't silently drop YAML options:
  unsupported configs stay in the YAML editor rather than being round-tripped through the form.
- **Not in v1:** A full visual editor for every Compose directive, arbitrary remote imports,
  a new scheduler, automatic pulls from search or automatic volume cleanup.
- **Done when:** An operator can compose a two-service test stack, save it without starting
  anything, review and start it, and later stop it without losing named-volume data.

### N13 · Docker Hub image discovery

- **Screen:** A picker in the configurator and on the Images page. Search by name and browse
  **Popular** and **Official** collections. Each result shows repository namespace, publisher
  badge where supplied, a popularity signal with its label, and supported tags/platforms where
  metadata is available.
- **Behavior:** Use [Docker Hub search](https://docs.docker.com/docker-hub/image-library/search/)
  for public repositories and only show ranking or badges supported by the selected interface.
  Popularity is not a security rating. Fetch on demand, use a small bounded cache, and show
  rate limits or unavailable metadata without blocking manual image entry. Show the selected
  tag, resolve it to a digest where possible, and warn when the target node's platform does
  not match. Selecting a result only fills the configurator; it doesn't pull or run the image.
- **Not in v1:** Mirroring registries, crawling Docker Hub, searching private registries or
  recommending untrusted images as inherently safe.
- **Done when:** The user can find an official test image, see its exact source and tag,
  add it to a draft without pulling, and still type a repository manually if discovery is down.

### How N10, N12 and N13 fit together

**Find an image → configure one or more services → save the draft → review changes → start.**
Keep manual image entry and YAML usable at every step. Design the first vertical slice around
one two-service stack before deciding which advanced Compose controls need forms.

### N17 · Backup coverage

- **Screen:** Backups → **Coverage**. List named Docker volumes by node with separate
  states for no matching plan, plan with no confirmed successful run, and unavailable data.
- **Behavior:** On opening the view, compare exact node and volume names against the
  existing inventory and backup records. A successful job is not a tested restore; show an
  unknown state whenever the underlying evidence is incomplete.
- **Not in v1:** Scanning files or archives, suggesting automatic deletion, or starting jobs.

### N18 · Saved views

- **Screen:** A **Save view** action beside existing filters. Give the view a short name and
  reopen its machine, status, and category selection in one click.
- **Behavior:** Store a bounded set of non-sensitive filter values for the signed-in user on
  that browser. Removing a favorite never changes the underlying monitors or alerts.
- **Not in v1:** Sharing views, syncing them, or storing endpoint URLs and credentials.

### N19 · Node rollout hold

- **Screen:** Updates → rollout review. An explicitly held Nexus node stays listed along
  with its version and an operator-readable reason for being skipped.
- **Behavior:** An admin sets and clears the hold. Enforce it at rollout execution as well
  as in review, so a change made after opening the preview is respected.
- **Not in v1:** Holding Docker image updates, automatic resumption, or bypassing the
  existing release verification and rollback safeguards.

### N20–N22 · Operators' daily tools

- **Storage usage trend:** Measure change over an explicit observation period from existing
  filesystem samples. Separate observations from forecasts and show insufficient data clearly.
- **Compare saved Compose vs. live:** Inspect comparable image, port and named-volume fields
  on request. Do not expose environment data; report unsupported or unknown rather than guessing.
- **Acknowledge active alerts:** See which operator is taking care of a firing alert. It still
  fires, repeats and recovers normally; never grant a permission or execute a command.

### N23–N25 · Replace a narrow workflow, not another whole application

- **Stack live logs (Dozzle-style):** Follow a small user-selected set of containers in a
  single stack, label every line with its source and filter locally. No log shipping,
  server-side history, background tails or broader log access.
- **Homepage label import:** Preview a bounded set of existing link metadata on demand.
  Import selected shortcuts through the normal dashboard editor. Ignore widget
  credentials and arbitrary labels; never make a request to an imported URL to validate it.
- **Cronjob check-in (Healthchecks-style):** Opt-in private callbacks report success or
  failure for an operator-configured expected interval. The existing hub worker and
  configured notification channels handle missing reports. A single Nexus hub cannot
  independently observe its own outage. No shell execution, arbitrary event payloads,
  collector or need to expose the hub publicly.

### N26–N34 · Budget first

All of them have a first version since 1.0.0-alpha.7. They fit because the binary and the panel got
smaller first; the sizes are in [scripts/size-budget.env](../scripts/size-budget.env). All of them
are optional, like everything above. The sketches below are what they were built from.

### N26 · Encrypted backups

- **Screen:** An **Encrypt archives** switch with a passphrase in the backup plan, and a clear
  marker on encrypted archives.
- **Behavior:** Archives are plain `.tar.gz` today and can hold `.env` files and the Nexus
  settings. Encrypt with an authenticated cipher before anything reaches the destination, and
  reuse crypto already in the binary. Restore refuses a wrong passphrase or a changed file before
  writing anything. Say plainly that a lost passphrase means a lost backup, and document how to
  decrypt without a running hub.
- **Not in v1:** Re-encrypting old archives, key servers or deduplication.
- **Done when:** An encrypted archive restores on a fresh machine with only the file and the
  passphrase, and a tampered one is rejected with the target unchanged.

### N27 · Disk health

- **Screen:** A **Health** view on the Storage page with disks, RAID arrays and ZFS pools per
  machine, plus an alert rule for a failing disk or degraded array.
- **Behavior:** Read SMART through an installed `smartctl`, RAID from the kernel and ZFS through
  the installed tools. Check rarely and don't wake sleeping disks. Show **Not available** when a
  tool or permission is missing, never a healthy state.
- **Not in v1:** Starting self-tests, repairs or bundling `smartctl`.
- **Done when:** Recorded output of a failing disk and a degraded array each raise one alert, and
  a machine without `smartctl` says so.

### N28 · Metrics history

- **Screen:** 24-hour, 7-day and 30-day ranges on the existing machine charts and the storage trend.
- **Behavior:** Machines keep ten minutes in memory today. Also write five-minute averages and
  peaks to a small file with a fixed maximum size on each machine. Show gaps as gaps.
- **Not in v1:** A time series database or per-container history. The storage page does estimate when
  a disk will be full, once it has seen five days.
- **Done when:** The history survives a restart, the file stays within its limit after a
  simulated month, and idle memory stays within budget.

### N29 · Uptime Kuma import

- **Behavior:** Read a version 1 JSON export, preview the monitors and create the selected ones.
  Version 2 has no JSON export; its metrics page only gives name, type and address, so mark the
  rest as defaults to review. Never import passwords or tokens silently; list what was skipped.
- **Not in v1:** History, status pages or reading Kuma's database.

### N30 · Scoped API keys

- **Behavior:** Named keys with the viewer or operator role and an expiry date, shown once, stored
  as a hash, revocable and recorded in the audit log. Scripts then no longer need a node token,
  which has full access.
- **Not in v1:** Admin keys, custom permission sets or OAuth.

### N31 · systemd services

- **Behavior:** List services per machine with their state, alert when a selected one fails, and
  let operators restart selected ones. Off by default on every machine; Nexus's own service is
  excluded from actions.
- **Not in v1:** Editing unit files, timers or a full journal viewer.

### N32 · UPS shutdown

- **Behavior:** Read battery state from an existing NUT server. After a set time on battery or
  below a set charge, shut machines down in a chosen order with the hub last. Needs the existing
  power switch on each machine; a lost NUT connection alerts and never triggers a shutdown.
- **Not in v1:** UPS drivers, or starting machines again automatically.

### N33 · Stacks from Git

- **Behavior:** Link a stack to a repository, branch and folder. Fetch on request, show the
  existing change review (N10), then deploy. Store read-only credentials on the machine that uses
  them, and never overwrite local edits silently.
- **Not in v1:** Automatic deploys, public webhooks or pushing back to the repository.

### N34 · Image vulnerability check

- **Behavior:** Run Trivy on demand in its own short-lived container on the chosen machine and
  show counts by severity with available fixes. Explain the download size first. Prefer scanning
  an exported image over giving the scanner the Docker socket.
- **Not in v1:** Scheduled scans, blocking updates or bundling a vulnerability database.

### N35 · Phone push

- **Behavior:** The installed web app (iPhone, Android) asks for permission on a tap. The hub then
  sends alerts encrypted, straight to the push service of the phone's browser, without a relay
  of our own. Existing channels such as ntfy keep working.
- **Needs:** HTTPS in front of the hub, because browsers allow push only on a secure connection. The
  simplest route is `tailscale serve`; see [Phones and browsers](monitoring.md#phones-and-browsers).
- **Not in v1:** Native phone apps. They need a central push relay and store accounts.

### N36 · Desktop app

- **Behavior:** A small Tauri app for Windows, macOS and Linux in its own repository
  (`nexus-app`). It remembers several hubs, opens the panel each hub serves, and shows status and
  alerts from the tray. Pages from a hub get no access to the computer.
- **Needs:** Device keys on the hub with the user's role, paired by a one-time code and revocable
  one by one; design them together with N30. The machine token must never be stored in an app.
- **Budget:** Aim for a download of at most 10 MB per system; a first prototype has to prove it.
- **Not in v1:** Store releases.

## Add an idea

1. **Problem:** Who needs it, and what are they doing today?
2. **Screen:** Where would they find it? What would they see first?
3. **Behavior:** One normal flow, one failure case, and the smallest useful first version.
4. **Budget and permissions:** Reuse existing data and roles where possible. If it needs a new
   dependency, service, polling loop or privilege, explain why. Keep the existing size gates.
5. **Acceptance:** What test would prove the feature works without touching a real home lab?
