# Storage overview

**Tools → Storage** lists reported filesystems across the machines already connected to
Nexus. It reuses the panel's existing host snapshots; opening the page does not create
another poller. Filter by machine or focus on mounts at 80% usage or higher. At 90% usage,
a filesystem is shown as critical. The overview does not add the capacities of mounts
together, because several paths may refer to the same storage. A machine whose snapshot
is unavailable does not contribute healthy-looking cached figures.

## How a disk fills up

Every machine notes how full its disks are every 6 hours and keeps the last 30 days in a small file
(`data_dir/disk-usage.json`). The storage page shows the change and, after five days, about how many
days are left until the disk is full. It is a straight line through what happened so far, not a
promise: one large download changes it. A machine that ran an older Nexus until now starts from
nothing.

## Health

**Storage → Health** shows, for every machine:

- **Drives** (hard disks, SSDs, NVMe): whether the drive itself reports a failure, unreadable or
  replaced sectors, how worn an SSD is, temperature and hours in use.
- **Software RAID** (Linux md): missing drives and running rebuilds.
- **ZFS pools:** degraded pools and drives with errors.

SMART values need `smartctl` on the machine. Install it with your distribution's package manager,
for example `sudo apt install smartmontools`. The page says so when it is missing. What can't be read
is shown as unknown, never as healthy. USB adapters often hide the SMART values, and a hardware RAID
controller hides its drives. Nexus in Docker sees no drives; use the native install for this.

Nothing runs in the background for the page. A reading is kept for 15 minutes, and a sleeping hard
disk stays asleep: Nexus shows its values from before. The [Disk health alert](alerts.md) checks
every 15 minutes while such a rule is on. Nexus starts no self-tests and repairs nothing.

## Docker and backups

**Docker usage** is a separate view. Choose a machine and select **Measure** to ask the
same Docker usage endpoint the node's image view uses. Results cover image, container,
volume and build cache categories; reclaimable values are Docker's estimates, not a
guarantee that the space can or should be deleted. No data is pruned here. The page has
no recurring Docker disk-usage job.

**Backup targets** opens the existing Backups page. Open a plan to view the destination
information Nexus can read for that plan, including free space when supported. The storage
overview itself does not connect to backup shares.
