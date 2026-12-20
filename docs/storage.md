# Storage overview

**Tools → Storage** lists reported filesystems across the machines already connected to
Nexus. It reuses the panel's existing host snapshots; opening the page does not create
another poller. Filter by machine or focus on mounts at 80% usage or higher. At 90% usage,
a filesystem is shown as critical. The overview does not add the capacities of mounts
together, because several paths may refer to the same storage. A machine whose snapshot
is unavailable does not contribute healthy-looking cached figures.

**Storage trend → Observe** compares recent readings while the Filesystems view is visible.
Observation is off by default. It reuses existing host snapshots instead of adding a request,
collector, permission or timer. Readings are held in memory only, limited to 30 minutes and
128 non-removable filesystems. Turning it off, hiding the browser tab, or leaving the view
clears the observations. No data is sent back to Nexus or saved in browser storage.

Only three or more independent readings over at least one minute qualify. Gaps, reboot or
clock changes, changed device/mount/filesystem names or capacity, and unusable readings break
continuity. Nexus cannot distinguish two replacements that report identical properties and
leave no observable gap. The trend is the net change in bytes used over the observed interval,
not a forecast of when the disk will fill; a change under 64 MiB is marked as little change.
Current pressure and its thresholds remain separate.

**Docker usage** is a separate view. Choose a machine and select **Measure** to ask the
same Docker usage endpoint the node's image view uses. Results cover image, container,
volume and build cache categories; reclaimable values are Docker's estimates, not a
guarantee that the space can or should be deleted. No data is pruned here. The page has
no recurring Docker disk-usage job.

**Backup targets** opens the existing Backups page. Open a plan to view the destination
information Nexus can read for that plan, including free space when supported. The storage
overview itself does not connect to backup shares. SMART, pool health, per-volume growth and historical trends across sessions are not available.
