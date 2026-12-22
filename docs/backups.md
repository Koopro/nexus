# Backups

Nexus saves Docker volumes, compose stacks, folders and its own settings on a schedule, to a
folder, an SMB or NFS share (for example on a NAS) or an SFTP server. It keeps as many archives
as you choose, restores them with a few clicks, and tells you through your monitoring channels
(ntfy, Telegram, Discord, Gotify, email, webhook) when a run fails.

Open **Backups** in the sidebar and choose **Add backup**.

## What a plan holds

| | |
| --- | --- |
| Machine | Which machine's data is saved. That machine makes the archive and sends it to the destination itself, so the data never passes through the hub. |
| What | Docker volumes, compose stacks (their folder with `compose.yaml` and `.env`), any files and folders, and the Nexus settings (`nexus.toml` and the data folder). |
| Where to | A folder, an SMB share, an NFS export or an SFTP server. **Test connection** writes and deletes a small file there. |
| When | Daily or weekly at a time, every few hours, or only by hand. The time zone is the browser's when the plan is saved. A run missed while the hub was off happens right after it starts again. |
| Keep | The newest *n* archives, and/or none older than *n* days. The newest archive is never deleted. Old archives are only cleaned up after a successful run. |
| Stop containers | Requests a clean Docker stop before copying a volume or stack, and restarts only the containers Nexus stopped. If discovery, shutdown or restart cannot be confirmed, the job reports a failure. Nexus never stops itself. |
| Encrypt | Off by default. Protects each archive with a passphrase before it leaves the machine, see [Encryption](#encryption). |
| Tell me | Notification channels from **Monitors → Notifications**. They hear about failures, and with "also when a backup worked" about every run. |

Each run writes one file, `<plan>-<id>_<YYYY-MM-DD_HHMMSS>.tar.gz` (UTC), laid out like this:

```text
manifest.json            plan, machine, Nexus version, time, items
volumes/<name>/...       a volume's files, with owners and permissions
stacks/<name>/...        a stack's folder
paths/<abs path>/...     e.g. paths/etc/nginx/nginx.conf
nexus/nexus.toml
nexus/data/...
```

It is a normal archive: `tar xzf` gets everything back by hand too, even without Nexus.

Volumes are read through Docker's archive API from a helper container that is created but never
started (`nexus-backup-…`, removed afterwards). No extra image is pulled and Nexus does not need
access to `/var/lib/docker`.

## Encryption

Archives can hold `.env` files, databases and the Nexus settings. With **Encrypt archives** on, an
archive is encrypted while it is written, so neither the share nor its other users can read it.
The file ends in `.tar.gz.age` and uses the open [age](https://age-encryption.org) format, so any
machine with the `age` program can open it without Nexus:

```sh
age -d -o backup.tar.gz nas-1a2b_2026-12-22_030000.tar.gz.age   # asks for the passphrase
tar xzf backup.tar.gz
```

- **A lost passphrase means a lost backup.** Nobody can recover it. Keep it somewhere that isn't
  on the machines you back up, such as a password manager.
- The hub stores the passphrase in `data_dir/backups.json` (mode 0600) for the scheduled runs and
  never shows it again. An *unencrypted* backup of the Nexus settings contains that file.
- A restore checks the whole archive first. A wrong passphrase, a changed file or one that is cut
  off is refused before anything is written.
- Changing the passphrase applies to new archives. For older ones, enter their passphrase in the
  restore dialog.
- A machine with a Nexus older than 1.0.0-alpha.6 refuses an encrypted plan instead of writing a
  readable archive. [Restore drills](restore-drill.md) work with unencrypted archives only.

## Destinations

**Folder.** Any absolute path on the machine, including a share you mounted yourself
(`/etc/fstab`, autofs). This always works, also when Nexus runs in Docker.

**SMB share** (Synology, QNAP, TrueNAS, Windows, Samba) and **NFS.** Nexus mounts the share
under `data_dir/backups/tmp` for the run and unmounts it afterwards. The password is passed to
`mount.cifs` in a credentials file that only Nexus can read and that is deleted right after the
mount. This needs:

- Nexus running as root (the default service does),
- `cifs-utils` for SMB or `nfs-common` for NFS (`sudo apt install cifs-utils nfs-common`),
- in Docker: `cap_add: [SYS_ADMIN]` (the image has both tools). Without that, mount the share on
  the host, bind it into the container and pick **Folder**.

**SFTP.** Any SSH server, with a password or a private key (OpenSSH format, no passphrase). On
first contact Nexus remembers the server's key fingerprint and refuses to send backups if it ever
changes. If you replaced the server on purpose, edit the plan and choose **Forget** next to the
server key.

Passwords and keys are stored on the hub in `data_dir/backups.json` (mode 0600) and never sent
back to the browser.

## Restoring

Open a plan, find the archive under **Archives** and choose **Restore**. For each item pick:

- nothing, to put it back where it came from (asks you to type a confirmation word), or
- another volume name or folder, to restore next to the current data and compare first.

Files in the archive overwrite existing ones; files that are not in the archive stay. You can
restore on another machine than the plan's, for example when moving to new hardware. After
restoring a stack, deploy it again; after restoring the Nexus settings, restart Nexus.

## Who may do what

Everyone signed in sees plans, history and archives. Operators may start a plan with
**Back up now**. Adding, changing and deleting plans, testing destinations and restoring need the
admin role, because a plan reads and writes files as the user Nexus runs as and holds share and
SSH passwords.

## Files and settings

| Where | What |
| --- | --- |
| `data_dir/backups.json` | Plans, with destination secrets (hub) |
| `data_dir/backups/history/<id>.jsonl` | The last 200 runs of each plan (hub) |
| `data_dir/backups/tmp/` | Archives being built or downloaded, mount points (each machine) |
| `features.backup` | `false` turns backups off on a machine (default `true`) |

## API

Hub (panel session): `GET`/`POST /api/backups`, `GET`/`PUT`/`DELETE /api/backups/{id}`,
`POST /api/backups/{id}/run`, `GET /api/backups/{id}/archives`,
`POST /api/backups/{id}/restore` (`{file, items: [{kind, name|path, target}], node, stop_containers}`),
`POST /api/backups/test` (`{node, destination}`). Runs and restores are jobs on the hub, read with
`/api/nodes/local/jobs/{job}`.

Every machine (agent token): `POST /api/v1/backup/{run,restore,archives,test}`, used by the hub.

## Backup freshness

Set a maximum age in hours on a backup plan (zero disables it). Backups lists the
last recorded success and flags overdue, missing or unknown freshness; plans
that need attention are linked from Dashboard. An unreachable machine reports
unknown. Changing the source machine, protected items or destination requires a
new success; renaming, pausing and scheduling changes do not reset freshness.
This reads existing run history, not the archives or their destinations, and
does not send new notifications. Test restores separately.

## Backup coverage

Open **Backups → Backup coverage**, choose a machine, and select **Check inventory**.
There is no background check. The snapshot reports each Docker volume as **No plan**,
**No successful run**, **Uncertain**, or **Run confirmed**. It compares exact Docker
volume names and the exact source machine against explicitly selected volume items.
A Compose stack backup saves its project files, not its volumes. Broad folder
backups and bind mounts do not count here.

A run is confirmed only when its saved archive record names the current plan items
without warnings, after the current volume was created and within the plan's maximum age
if configured. An older-format record, missing creation time, an overdue run, or data
that cannot be read is uncertain. A paused or manual plan can still have a historical
confirmed run; that does not schedule future protection. The snapshot does not read the
destination or confirm that the archive still exists or restores. Test recovery separately.

## Requested container shutdown

With **Stop containers while copying** enabled for Docker data, Nexus checks the
relevant containers before writing. A discovery error, paused/restarting container,
container that would be removed on stop, Swarm-managed task,
failed stop, or non-zero exit from a requested stop aborts the operation. Containers
already stopped by this job are restarted, and restart failures are reported. A
failed backup does not advance backup freshness; if restart fails after a restore,
files may already have changed.

Nexus serializes its own stop windows on the node; it does not prevent another tool
from starting or replacing containers. Use a maintenance window, and verify database
recovery to a separate volume. This does not certify that previously stopped
containers shut down cleanly or that an older backup is restorable.
