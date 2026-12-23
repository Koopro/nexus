# API

All routes need `Authorization: Bearer <agent_token>`, a panel session or, on the hub, an
[API key](users.md#api-keys) (`Authorization: Bearer nxk_...`). Use a key for scripts: the agent token
can do everything.

| Method | Path | |
| --- | --- | --- |
| GET | `/api/v1/info` | Name, version, OS, enabled features, Docker version |
| GET | `/api/v1/system` | Current CPU, memory, disks, networks, temperatures |
| GET | `/api/v1/system/history` | Last 10 minutes of CPU, memory and network; `?since=<unix time>` returns only newer points, `?range=day\|week\|month` averages and peaks |
| GET | `/api/v1/storage/health` | SMART values, software RAID and ZFS pools; kept for 15 minutes |
| GET | `/api/v1/storage/trend` | How full each disk was in the last 30 days |
| GET | `/api/v1/services` | systemd services and their state (`features.services`) |
| POST | `/api/v1/services/{name}/restart` | Restart one; operators |
| GET | `/api/v1/containers` | All containers |
| GET | `/api/v1/containers/{id}` | Docker inspect |
| GET | `/api/v1/containers/{id}/stats` | CPU, memory, network, PIDs |
| POST | `/api/v1/containers/{id}/{start\|stop\|restart\|pause\|unpause\|kill}` | Control |
| WS | `/api/v1/containers/{id}/logs?tail=N` | Log stream |
| WS | `/api/v1/containers/{id}/exec?cmd=&user=` | Console |
| WS | `/api/v1/shell` | Host shell |
| POST | `/api/v1/power/{reboot\|shutdown}` | Power |
| | `/api/v1/stacks`, `/images`, `/volumes`, `/networks`, `/registries`, `/jobs`, `/docker/usage` | Managing Docker; see [docs/docker.md](docker.md) |
| POST | `/api/v1/backup/{run\|restore\|archives\|test}` | Backups, driven by the hub; see [docs/backups.md](backups.md) |
| | `/api/v1/autoupdate`, `/autoupdate/run`, `/autoupdate/history` | Automatic updates; see [docs/updates.md](updates.md) |
| GET | `/api/v1/network` | Devices and links found on this node's LAN, scan status |
| POST | `/api/v1/network/scan` | Start a scan now |
| GET | `/api/v1/plugins` | Installed packages, connections (without tokens) and the official catalog |
| GET | `/api/v1/plugins/summary` | The key values of every connection, for start page tiles and alerts (cached for 50 s) |
| GET | `/api/plugin-catalog` | Hub: official plugins of the latest release with their signed list; admins |
| GET, PUT, POST | `/api/report` | Hub: weekly report settings and preview; save; send now |
| GET, PUT | `/api/ups` | Hub: UPS settings (without password) and state; save as admin. `POST /api/ups/test` reads a UPS once |
| GET, PUT | `/api/notifiers/language` | Hub: language of all messages, `{"language": "de"}`; save as admin |
| GET, POST, DELETE | `/api/push`, `/api/push/{id}` | Hub: own devices that get messages |
| GET, POST, DELETE | `/api/keys`, `/api/keys/{id}` | Hub: API keys; admins |
| POST | `/api/v1/plugins/review` | What a package (`{"official": id}`, with `signed` for one from the catalog, or `{"text": ...}`) would allow; nothing is saved |
| POST | `/api/v1/plugins/packages` | Install or update a reviewed package (`sha256` must match); admins |
| PUT, DELETE | `/api/v1/plugins/packages/{id}` | Turn actions off or make them admin-only; uninstall; admins |
| POST | `/api/v1/plugins/connections` | Connect an app (checked with the package's test request); admins |
| PUT, DELETE | `/api/v1/plugins/connections/{id}` | Edit (a new address needs the token again); remove; admins |
| GET | `/api/v1/plugins/connections/{id}/pages/{page}` | A plugin page as plain values |
| POST | `/api/v1/plugins/connections/{id}/run/{action}` | Run a *changes* action, `{"params": {...}}`; operators |
| POST | `/api/v1/plugins/connections/{id}/admin/{action}` | Run an *admin* action; admins |
| GET, POST | `/api/v1/plugins/connections/{id}/forms/{form}` | Load a settings form; save changed fields `{"values": {"/Pointer": v}}`; admins |
| GET, POST | `/api/v1/remote` | Remote access through Tailscale: state, address and sign-in link; install it and start the sign-in; admins |
| GET | `/api/v1/apps/port?want=8096` | That port or the next free one, this machine's addresses, and on a rented server the address to publish on (`bind`) or a warning (`open`); operators |
| GET | `/api/v1/apps/folders?path=/mnt` | Names of the folders in there, without system and hidden ones; operators |

On the hub, `/api/nodes/{node}/…` maps to `/api/v1/…` on that node (`local` is the hub itself),
plus `/api/auth/{login,logout,me}`, `/api/nodes` to list, add and remove nodes, and the dashboard:
`GET`/`PUT /api/dashboard` (layout and look, stored in `data_dir/dashboard.json`),
`GET /api/dashboard/icon?src=<icon name or image URL>` (fetched once from
[dashboard-icons](https://github.com/homarr-labs/dashboard-icons) or the URL, then served from
`data_dir/icons`), `GET /api/dashboard/icons` (names for the icon picker) and
`POST /api/dashboard/ping` (`{"urls": [...]}`, is each app answering).

Machines can add themselves. An admin's panel announces a random token with
`POST /api/nodes/invite` (`{"token": "<64 hex characters>"}`), and the install command carries it.
When the install is done, the machine calls `POST /api/join` with `Authorization: Bearer <token>`,
and the hub connects back to the address the call came from, on port 8790. The hub keeps only the
token's hash. An invitation works once and ends after 24 hours; without one the call is refused.

Terminal WebSockets carry keystrokes and output as binary frames, and resizes as text frames:
`{"type":"resize","cols":120,"rows":32}`.
