# Optional database restore drill

A regular backup success does not prove that the copied database starts or that a record
can be read. An administrator can run a separate, manual **Restore drill** from an eligible
backup archive. It does not replace the ordinary Restore button or change the backup clock.

1. Enable the drill on the Docker hub with `[features]` and `restore_drill = true` in
   `nexus.toml`, then restart the hub. It is off by default. Use an admin session over
   HTTPS or HTTP on loopback.
2. Select an archive in **Backups → plan**. The first version only supports recorded,
   current-plan volume backups on this hub, stored at a `Folder` destination. An
   already mounted, trusted folder can also be selected. NAS connection types, remote
   machines, and arbitrary volume archives are not supported. Use an archive created
   while the database was stopped cleanly.
3. Choose the PostgreSQL 17 or MongoDB 8 Nexus preset, the volume, and an existing
   application database and populated table (PostgreSQL's `public` schema) or MongoDB
   collection. Identifiers start with a letter or digit and use ASCII letters, digits or
   underscores. The official image pinned by that preset must already be on the hub; the
   drill does not pull anything.
4. Start the drill and distinguish **volume restored** from **login and record verified**.
   A missing or empty table, an unreadable archive, insufficient space, and an unreachable
   Docker engine never count as a verified sample. A passing result says nothing about
   other tables, all data, point-in-time recovery, a production cutover or access for other users.

The test reads one archive without changing it and creates a single run-owned Docker volume
and one non-privileged container with no external network, no published ports, no binds,
a read-only root filesystem and bounded resources. The preset's stored credential is read
only inside the container. Raw database rows, credentials and database diagnostic logs are
not returned. There is no periodic work, no extra runtime, and no contact with the running
source. The upper bounds are 256 MiB compressed archive, 1 GiB expanded database and one
concurrent drill. It refuses to write if it cannot measure sufficient scratch and Docker
filesystem space. A native hub must be able to read the daemon's local volume mountpoint;
the standard Docker Compose installation uses its existing read-only `/host` mount.
Ordinary backups can handle larger databases. The test removes its own
resources at the end. If cleanup cannot be confirmed after a Docker failure, report the
run's marked identifier; do not prune unrelated resources. After forcibly terminating
Nexus mid-drill, inspect the matching `dev.koopro.nexus.restore-drill` labels on the host
before removing only that run's container and volume.

A drill result is a short-lived job outcome (retained by the normal jobs service until
eviction or Nexus restart). It does not enter backup history or reset freshness monitoring.
