# Home Assistant

The **Home Assistant** page shows every Home Assistant that a Nexus machine can reach: status,
version, available updates, backups, logs and entities, with restart, update and "back up now".

## How Nexus finds it

| Install type | How it's found | What works without a token |
| --- | --- | --- |
| Container (`docker run`, compose) | Docker container with a Home Assistant image on the machine | Status, version (image label), newest release, logs, restart (container) |
| Supervised | `homeassistant` container next to `hassio_supervisor` | Same as Container |
| Home Assistant OS / other machines | Network scan: port 8123 or mDNS `_home-assistant._tcp` | Reachability |

Nexus can't run on Home Assistant OS itself, so an HAOS box is reached over the network from
another Nexus machine. Add it from "Found on your network" or with **Connect Home Assistant**.

## Access token

Everything else uses Home Assistant's own API and needs a long-lived access token (Home Assistant:
your profile, **Security**, **Long-lived access tokens**). Use an administrator account: backups,
logs and updates are admin-only in Home Assistant.

- The token is stored on the Nexus machine that talks to Home Assistant, in
  `data_dir/homeassistant.json` (mode 0600). The API never returns it.
- It is only sent to the address it was saved with. Changing the address drops the token, so a
  stolen panel session can't redirect it to another host. Redirects are not followed.
- Remove it any time under the instance's **Settings**; revoke it in Home Assistant as well.

## What each action uses

| Action | Home Assistant API |
| --- | --- |
| Status, version, update list | `GET /api/config`, `GET /api/states` (`update.*` entities) |
| Install update | `update.install` (with `backup: true` when offered) |
| Backups, back up now | WebSocket `backup/info`, `backup/generate_with_automatic_settings` (falls back to a full backup to the local location). Needs 2025.1 or newer |
| Logs | Docker logs on the machine; otherwise `/api/hassio/core/logs` (Supervisor) or `/api/error_log` |
| Restart | `homeassistant.restart`; "Restart container" restarts the Docker container instead |
| Entities | `GET /api/states`, `homeassistant.toggle` |

A Container install has no update entity for Home Assistant itself. Nexus compares the image
version with https://version.home-assistant.io/stable.json and shows how to update
(`docker compose pull && docker compose up -d`).

Turn the feature off per machine with `homeassistant = false` under `[features]`.
