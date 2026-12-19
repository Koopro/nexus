# Nexus feature backlog

A working list for discussing features, not a release commitment. **Draft** means the first
version is sketched below. It does not mean it is approved for development. Add more ideas at
the bottom, compare them, then pick one to design and test.

## Before the next release

**G0 · Confirm requested container shutdown before making or restoring a volume backup.**
If Nexus cannot discover or stop the relevant containers, it must stop the job before creating
the archive or writing restored data. Attempt to restart containers already stopped by that
job and report restart failures separately. A failed stop must not advance backup freshness.
Prove the happy path and failure cases with synthetic PostgreSQL and MongoDB data on isolated
Docker, including a restore to a fresh volume. This is a reliability gate, not a new feature.

## Feature shortlist

| ID | Idea | What it helps answer | Status |
| --- | --- | --- | --- |
| N01 | Change timeline | What changed just before this went down? | Draft · first design candidate |
| N02 | Restore drill | Can I actually recover from this backup? | Draft · after G0 |
| N03 | Storage overview | Where am I running out of space? | Draft |
| N04 | Update preflight | What might be affected before I update? | Draft |
| N05 | Service dependencies | What else depends on this machine or service? | Draft |
| N06 | Database editor polish | Can I edit a value without thinking about JSON syntax? | Draft |
| N07 | Jellyfin health card | Is Jellyfin up, and is transcoding adding load? | Draft |
| N08 | Redacted support export | What can I safely send when something breaks? | Draft |

## First-pass designs

### N01 · Change timeline

- **Screen:** A **Timeline** tab per machine. Lightweight list with time, type and affected
  service; quick filters for 24 hours / 7 days and updates / incidents / backups / admin actions.
  Example: `21:04 image updated → 21:06 monitor down → 21:09 container restarted`.
- **Behavior:** Combine already recorded events, sort by time and link to the source entry.
  Show gaps or missing history. Sequence does not imply causation. An operator must not gain
  access to events normally visible only to an admin.
- **Not in v1:** No new event collector, continuous log streaming or guessed root causes.
- **Done when:** The example renders in order across two time zones, links work, and a viewer
  cannot see restricted audit details.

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

## Add an idea

1. **Problem:** Who needs it, and what are they doing today?
2. **Screen:** Where would they find it? What would they see first?
3. **Behavior:** One normal flow, one failure case, and the smallest useful first version.
4. **Budget and permissions:** Reuse existing data and roles where possible. If it needs a new
   dependency, service, polling loop or privilege, explain why. Keep the existing size gates.
5. **Acceptance:** What test would prove the feature works without touching a real home lab?
