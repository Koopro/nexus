# Manual Docker update review

On a machine, choose **Update** for a Docker image, an individual container, or a stack.
The review shows existing containers that match the manual action and other containers in stacks
that an image update may redeploy. It is a point-in-time read, not a guarantee of which containers
Compose will recreate. A stack can also start new services or remove orphans. The image tag is
a reference, not a version guarantee; the new digest is not known before pulling.

Backup evidence is shown only when a Docker volume used by the container is explicitly listed
in a backup plan on this machine. A stack-file backup does not count as a volume backup. Last
success uses the plan's current scope; it does not prove that the archive is still available or
that data is restorable. Bind mounts are out of scope. Monitor matches only use explicit Docker
checks of the same node and full container ID or name. If a read fails, the review shows unknown
instead of showing a successful check or no configured backups.

Only these existing reads happen when opening the review; no registry checks, timers, permissions
or new runtime dependencies are introduced. Existing operator restrictions and update actions still
apply. Cancelling leaves Docker untouched. Image rollback cannot reverse a data migration.
