# API

All routes need `Authorization: Bearer <agent_token>` or a panel session.

| Method | Path | |
| --- | --- | --- |
| GET | `/api/v1/info` | Name, version, OS, enabled features, Docker version |
| GET | `/api/v1/system` | Current CPU, memory, disks, networks, temperatures |
| GET | `/api/v1/system/history` | Last 10 minutes of CPU, memory and network; `?since=<unix time>` returns only newer points |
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
| GET, POST | `/api/v1/homeassistant` | Home Assistant instances with status, and ones found on the network; connect one |
| PUT, DELETE | `/api/v1/homeassistant/{id}` | Rename, change address or token; forget |
| POST | `/api/v1/homeassistant/{id}/{restart\|update}` | Restart; install an update entity |
| GET, POST | `/api/v1/homeassistant/{id}/backups` | List backups; back up now |
| GET | `/api/v1/homeassistant/{id}/logs?lines=N` | Last log lines |
| GET | `/api/v1/homeassistant/{id}/entities` | Entities and states |
| POST | `/api/v1/homeassistant/{id}/entities/{entity_id}/toggle` | Switch a light, switch, fan, input_boolean or automation |

On the hub, `/api/nodes/{node}/…` maps to `/api/v1/…` on that node (`local` is the hub itself),
plus `/api/auth/{login,logout,me}`, `/api/nodes` to list, add and remove nodes, and the dashboard:
`GET`/`PUT /api/dashboard` (layout and look, stored in `data_dir/dashboard.json`),
`GET /api/dashboard/icon?src=<icon name or image URL>` (fetched once from
[dashboard-icons](https://github.com/homarr-labs/dashboard-icons) or the URL, then served from
`data_dir/icons`), `GET /api/dashboard/icons` (names for the icon picker) and
`POST /api/dashboard/ping` (`{"urls": [...]}`, is each app answering).

Terminal WebSockets carry keystrokes and output as binary frames, and resizes as text frames:
`{"type":"resize","cols":120,"rows":32}`.
