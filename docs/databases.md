# Private database stacks

The **Databases** page shows containers from the official PostgreSQL and MongoDB image
repositories, including ones created outside Nexus. It uses the existing Docker inventory
polling. Filter by SQL/NoSQL or search by container, stack or machine; follow the existing
container/stack links for management. Unavailable Docker results are not shown as healthy.
Host ports are what Docker reported, not a network reachability or security test. The overview does not connect to databases by itself. A separate opt-in **Browse data** view
is available for supported local preset containers.

Use **New database** there, or on a Linux machine with Docker and Compose go to
**Docker → Stacks → New stack**. Choose
**PostgreSQL · SQL** or **MongoDB · NoSQL**, give it a unique stack name, and choose whether
to deploy it now. These are presets in the existing Stack workflow, not a second Nexus service.
Nexus does not need a database server to run.

- Each database runs on its own **internal Docker network**. There is no published host port,
  host-directory bind mount, Docker socket mount, privileged container, or added capability.
  Only attach trusted clients to that private network. Keep it private; this preset does not
  set up database TLS or access from another machine.
- The service generates 32 random bytes for its initial admin credential on first boot and
  stores the hex form as a mode-0400 file **inside the data volume**. The official image reads
  it through its `*_FILE` entrypoint option. Nexus does not handle or display the password.
  The credential and database data must be backed up and restored together. Treat those backups
  as sensitive, keep them private and encrypted at rest, and do not delete the data volume when
  you only intend to stop or replace a container. Do not edit the password file to rotate a
  credential; change the account using the database's native tools and update the kept secret.
- On the Docker host, an authorized administrator can read the stored password from the
  container, e.g. `docker compose -p <stack-name> exec -T db cat <credential-path>` executed
  from that stack's directory. Keep this out of shared terminal captures and job logs. Use the
  bootstrap account **nexus_admin** only to administer the database; create a dedicated account
  with the least privileges for each app. Existing Nexus users with full Docker editing or
  console privileges are trusted to access the containers and their volumes.
- PostgreSQL 17 brings up the `app` database with SCRAM authentication and works on amd64,
  arm64, and armv7 images where Docker supports them. MongoDB 8 uses the `admin` authentication
  database; application databases appear on first write. The MongoDB image does not support
  armv7 and requires a supported CPU on amd64 or arm64.
- Images use fixed multi-architecture digests. Plan tested patches deliberately: refreshing a stack
  does not pull a different digest or perform a major database upgrade by itself.

## Connect an application

Attach only the application service to the same Compose `private` network and connect it to
`db:5432` (PostgreSQL) or `db:27017` (MongoDB) inside that network. If your application is in
another Compose project, define the already created `<stack-name>_private` network there as
`external: true`, and attach just that trusted service. Don't publish the database port.
Give the app its own database role, and supply its credential through that app's private
secret mechanism rather than a checked-in environment file.

No databases are started on existing Nexus installations. Each provisioned server consumes
its own resources. MongoDB in particular is not a lightweight choice for a small Pi: its
[WiredTiger cache and other memory](https://www.mongodb.com/docs/v8.0/core/wiredtiger/#memory-use)
must fit your workload. Measure first; size a container memory limit and the cache together
rather than setting a small limit blindly. These presets do not promise a RAM budget.

This first version provisions a database server. It is not a query console, user manager,
replication setup, or a database-consistent backup tool. Use a native dump or a tested
quiesced snapshot for live database backups.

| Engine | Credential path |
| --- | --- |
| PostgreSQL | `/var/lib/postgresql/data/.nexus-admin-password` |
| MongoDB | `/data/db/.nexus-admin-password` |

For a disposable Docker host, `scripts/smoke-database-presets.sh` (Node.js 22.18+ and Docker
Compose v2) validates both rendered templates, checks that a client needs authentication,
and makes sure synthetic data survives container removal and recreation. It removes only its
own unique projects and their volumes.

## Record browser (opt-in)

On the hub, set `database_browser = true` under `[features]` in `nexus.toml` to enable it.
It is off by default. Open Nexus over HTTPS or loopback, sign in as Nexus administrator,
then use **Databases → Browse data** on a running, unchanged PostgreSQL or MongoDB preset
on that hub. Remote agents, custom images, IP addresses, raw SQL and raw MongoDB commands
are not accepted. The hub uses the clients already inside the database images; it does not
publish ports, install a driver, or add a background service. Only use trusted Docker
hosts and images. Docker host administrators are already able to see the running containers.

Use a separate application database account. PostgreSQL needs CONNECT on the application
database, USAGE on the intended schema, SELECT on the table and UPDATE only on the editable
columns. The table must have one primary-key column to edit. MongoDB needs a custom role in
the selected database, granting only find and update on intended collections (and optionally
listCollections). The browser rejects bootstrap/admin accounts. It uses the entered password
for the current page; Nexus does not store it in configuration or log it. Disconnect when done.

You can view tables and documents, filter the current page and save one existing scalar
field at a time. Keys, nested fields, inserts, deletes and schema changes are not exposed.
Enter strings as plain text, use the toggle for booleans, and edit numbers or null
in JSON mode without losing numeric precision. A newer database value causes a
conflict, not a silent overwrite. **Reload current value** rereads the displayed
page and keeps your draft in the dialog. If the exact field is still on that page
and editable, review its current value before choosing **Use current value as the
baseline**. That does not save anything; press **Save field** separately. If the
field is missing or has moved to another page, find it again rather than retrying
against the wrong row.
There are per-request limits on page size, result bytes and execution time. If a save times
out, reload the row before retrying; the database might already have accepted the write.
