# Service passport

Open **Docker → Containers → (container) → Service info**. This optional tab links to the
host and Compose stack and lists the actual named volumes attached to the container.
For each named volume, it looks for an exact, case-sensitive volume item on the same
machine in the existing backup plans. A stack-file backup, a path item, and a volume
with the same name on another machine never count. Bind mounts are not matched. A
matching plan is not proof of an archive or a working restore; the last successful run
shown is the one the Backups screen reports for this plan's current scope.

An operator or admin can add an optional plaintext note and up to 12 **Depends on**
links to Docker services, registered machines, or existing monitors. **Used by** lists
up to 24 direct container service links pointing at the open service. Links do not run
checks, infer causes, or trigger actions or restarts. A missing, inaccessible, or
offline Docker inventory does not expose a link's name from old data. The screen
reuses existing fleet, monitor and backup data without starting its own poller.
A running status is not a guarantee of application health; if a Compose service has
replicas, the groups are summarized. Standalone containers are identified by their
Docker ID, while Compose services are identified by the Nexus machine ID, project
and service labels. Recreating a standalone container does not transfer its passport.

Viewers may read passports. Do not put credentials, tokens, private URLs or other
secrets in a note: it is readable by signed-in users who can read the service.
The hub stores records in an owner-readable file in its data directory.
Edits are compared against the previously loaded revision. To remove an unused record,
clear its note and all outgoing links and save before removing the container or
machine. Manual links do not change Docker, Compose, any monitor or any backup plan.
