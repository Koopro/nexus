# Managing Docker (instead of Portainer)

Every machine's page has tabs for **Containers**, **Stacks**, **Images**, **Volumes** and
**Networks**. Everything runs on the machine itself through its Nexus agent, so it works the
same for the hub and for a Pi or NAS added to it.

Turn it off per machine with `docker_manage = false` under `[features]` in `nexus.toml`;
listing, logs, consoles and start/stop stay available as long as `docker = true`.

## Stacks

A stack is a Docker Compose project. Nexus keeps the files of the stacks it manages in
`data_dir/stacks/<name>/` (`compose.yaml`, `.env`, `stack.json`, readable only by the Nexus
user) and runs `docker compose --project-name <name>` for deploy, update (pull and redeploy),
start, stop, restart and take down. A save is checked with `docker compose config` first and
rejected with compose's own message if the file is wrong.

Needs the Docker Compose plugin on the machine (`docker compose version`). Docker's official
packages include it (`docker-compose-plugin`); the standalone `docker-compose` also works. The
Nexus container image ships the CLI and the plugin.

## Stacks from Git

**New stack → From Git** reads the compose file of a repository over https (GitHub, GitLab, Forgejo,
Gitea and others): address, branch and file. For a private repository add a token with read access
to only that repository. It stays on the machine, in the stack's `stack.json` (mode 0600), and is
never sent back to the browser or to another address.

Later, **Check Git** on the stack's page fetches the file again and puts a newer version into the
editor. Nothing is saved or deployed until you do it. When the file was also changed in Nexus, the
page says so first. `.env` values you set stay yours.

Nexus reads only the compose file and the `.env` next to it. Files the stack mounts from its folder
(`./config`) are not copied, and `include` or `extends` of other files doesn't work. Needs `git` on
the machine; the Nexus container image doesn't have it. There are no automatic deploys and no webhooks.

## Moving off Portainer

1. Open **Stacks**. Stacks Portainer started are listed with the label *From Portainer*.
2. Open one and press **Take over**. Nexus copies its compose file and its `stack.env`/`.env`
   from Portainer's data volume. The running containers are not touched.
3. From now on edit and deploy it in Nexus. The compose project name stays the same, so the
   next deploy updates the same containers.
4. When every stack is taken over, stop and remove the Portainer container. Keep the
   `portainer_data` volume until you are sure: if a compose file uses relative paths like
   `./config:/config`, Nexus keeps pointing them at the old folder inside that volume (the stack
   page says so). Move that data to an absolute path and change the file to drop the dependency.

Nexus finds Portainer's files by translating `/data/compose/<id>/…` through the mounts of the
Portainer container, so the Portainer container must still exist when you take over (it may be
stopped). If the file can't be read, paste it into the stack page and save: that takes the
stack over too. For a stack Portainer pulled from Git, take it over the same way and then use
**Connect to Git** on its page.

Running Nexus itself in Docker: relative paths in compose files resolve inside the Nexus
container, which Docker on the host doesn't see. Use absolute paths or named volumes there, and
mount `/var/lib/docker/volumes` read-only into the Nexus container if it should read
Portainer's files. A native install has neither limitation.

## Containers

**New container** and **Edit** use the same form: image, name, command, ports, volumes (a
volume name or an absolute host path), environment, restart policy, networks, labels, memory
and CPU limits, hostname, user, privileged.

Editing recreates the container, as Docker can't change these settings in place. Nexus renames
and stops the old container, creates the new one, connects its networks and starts it; if any
step fails the old container is renamed back and started again. Settings the form doesn't show
(devices, capabilities, log driver, healthcheck, DNS, …) are carried over unchanged, and
anonymous volumes are handed to the new container so their data stays. Values that came from the
image (its environment, command, entrypoint, labels) are left out, so a newer image brings its
own.

Containers of a Compose stack can be edited too, but the next deploy of the stack undoes it; the
form says so and links the stack.

## Image updates

**Images → Check for updates** asks each registry for the current digest of every image a
container uses (`docker`'s distribution API, with stored logins) and remembers the answer for
three hours. **Update** pulls the image and moves every container on it over: stacks are
redeployed with `docker compose up`, standalone containers are recreated as above. A container
for an image that was built locally can't be checked.

Nexus won't recreate the container it runs in, as that would stop the update halfway; update
Nexus itself with `docker compose pull && docker compose up -d` or `nexusctl`.

## Security check

**Images → Check for security holes** (the shield next to an image) runs
[Trivy](https://github.com/aquasecurity/trivy) on that machine and shows the known holes by severity,
which of them a newer version fixes, and whether the distribution inside the image still gets
updates. The result stays until the next check.

It runs only when you ask. The first check downloads the scanner and its list of known holes; they
take 2 to 4 GB of disk space in the end. The scanner's version is fixed by its digest, it runs in a
container that is removed afterwards, and it has no access to Docker: Nexus hands it the image. The
image itself is not uploaded anywhere. To free the space, delete the volume `nexus-trivy-cache` and
the image `aquasec/trivy`.

A long list is normal for older images. Most holes can't be used in a home network; an outdated
system or an app that faces the internet matters most.

## Registries

**Images → Registries** stores logins for private registries (GitHub, GitLab, self-hosted) per
machine in `data_dir/registries.json` (mode 0600). Passwords and tokens are never sent back to
the panel. They're used for pulls, update checks and stack deploys; for compose, Nexus writes a
temporary Docker config with these logins merged into the user's own and deletes it afterwards.

## Long-running tasks

Pulls, deploys, updates and recreations run as background jobs on the machine. The panel shows
their log live; closing the dialog doesn't stop them. `GET /api/v1/jobs` lists the last 50,
`GET /api/v1/jobs/{id}?from=N` returns new log lines.

## API

All under `/api/v1` on a node (through the hub: `/api/nodes/{node}/…`).

| Method | Path | |
| --- | --- | --- |
| GET, POST | `/stacks` | List (managed and found), create `{name, compose, env, deploy}` |
| GET, PUT, DELETE | `/stacks/{name}` | Files and containers; save (`deploy`); take down and forget (`?volumes=true` deletes volumes) |
| POST | `/stacks/{name}/{deploy\|update\|start\|stop\|restart\|down}` | Job |
| POST | `/git/compose` | Compose file and `.env` from a repository as they are now; saves nothing |
| POST | `/stacks/{name}/adopt` | Take over a stack started elsewhere |
| POST | `/containers` | Create `{spec, pull, start}`, job |
| GET | `/containers/{id}/spec` | Editable settings |
| POST | `/containers/{id}/recreate` | `{spec?, pull}`; without spec: pull and recreate as is. Job |
| POST | `/containers/{id}/rename` | `{name}` |
| DELETE | `/containers/{id}?force=&volumes=` | Remove |
| GET | `/images` | Images with the containers using them |
| POST | `/images/pull`, `/images/update` | `{image}`, job |
| GET, POST | `/images/updates` | Last check results; start a check (job) |
| GET, POST | `/images/scans`, `/images/scan` | Last security checks; check `{image}`, job |
| POST | `/images/prune` | `{all}` |
| DELETE | `/images/{id}?force=` | Remove |
| GET, POST | `/volumes` | List, create `{name, driver}` |
| DELETE | `/volumes/{name}?force=` | Remove |
| GET, POST | `/networks` | List, create `{name, driver, subnet, gateway, ip_range, parent, internal, attachable, ipv6}` |
| DELETE | `/networks/{id}` | Remove |
| POST | `/networks/{id}/{connect\|disconnect}` | `{container, ip?}` |
| POST | `/volumes/prune`, `/networks/prune` | Remove unused |
| GET | `/docker/usage` | Disk usage, compose version |
| POST | `/docker/prune` | `{containers, images, all_images, networks, volumes, build_cache}` |
| GET, POST | `/registries` | Logins (without passwords); add `{server, username, password}` |
| PUT, DELETE | `/registries/{id}` | Change, remove |
| GET | `/jobs`, `/jobs/{id}?from=N` | Background tasks and their log |

## Live stack logs

On a stack's **Containers** section, open **Stack logs**, select up to four running
containers, then choose **Start live logs**. Each row shows its source. Use the plain text filter
to narrow the current buffer, and turn Follow off to read an earlier section. Order is the arrival
order of each source, not a reconstruction of a distributed timeline.

This works with the existing viewer role and Docker logging support. The node verifies each
full container ID against the exact Compose project and running state using Docker's container
list, not a selection-time inspect. It then uses the existing read-only log transport, whose
Docker library may check the framing on older or ambiguous Engine responses. The viewer starts with at most
100 lines per source and holds at most 400 lines in this browser window. Nexus bounds chunks after Docker decoding and limits the forwarded rate and concurrent streams.
Stalled sends time out, and sessions end after 15 minutes; restart them manually if needed.
Closing, leaving or hiding the view stops the streams. Nexus
does not archive this output or restart failed connections automatically. Docker or your logging
driver retains logs as before; application output can contain sensitive data.
