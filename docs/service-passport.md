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

## Optional service runbooks

In the same **Service info** tab, choose **Add runbook** to record first steps for
troubleshooting this service. The optional plain-text instructions, checklist
(up to 10 steps) and reference links (up to six) are shown to viewers. Operators
and admins can edit the template. An empty saved template removes the runbook.
Like the service passport, it is scoped to the machine and Compose project/service
or standalone container ID. Concurrent edits are rejected rather than overwritten.

You can check off steps while reading. Checkmarks reset on reload or when leaving
the service tab; they are not saved to the server or shared with other users.
Links must be complete HTTP(S) URLs without embedded credentials. Nexus never
fetches the URLs or executes instructions. Links open only on click; a new tab
receives neither an opener nor a Referer header. Keep passwords, private URLs and
tokens out of all fields. Nexus reads the optional template when this tab opens
without adding a poller or background service. Runbooks are stored privately in
the hub data directory, separately from the service passports file so older
builds can still read their passports after a binary rollback.
