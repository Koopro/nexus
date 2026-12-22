# Home Assistant

Home Assistant is a [plugin](plugins.md#home-assistant). Connect it under **Plugins** with its
address and a long-lived access token (Home Assistant: your profile, **Security**, **Long-lived
access tokens**). Use an administrator account: backups, the log and updates are admin-only in
Home Assistant.

| Page | Shows | Actions |
| --- | --- | --- |
| Overview | name, version, state, safe and recovery mode, time zone, update entities | back up now, check configuration, restart (admin), core settings (admin) |
| Updates | update entities with a new version | install, back up and install (admin) |
| Backups | last and next automatic backup, backup list | back up now with the automatic settings, full backup on Home Assistant |
| Lights and switches | lights, switches, fans, on/off helpers | toggle |
| Automations | automations, scripts, scenes | run, toggle, activate |
| Sensors | sensors and binary sensors | – |
| Log | the last 300 lines of Home Assistant's log | – |

**Core settings** edits name, elevation, home radius, time zone, country, currency and language
over Home Assistant's WebSocket API (`config/core/update`). Only the changed fields are sent.

Backups need Home Assistant 2025.1 or newer. "Back up now" uses the automatic-backup settings;
if those were never set up, use "Full backup on Home Assistant".

## Coming from the built-in page

Up to 1.0.0-alpha.4 Nexus had its own Home Assistant page. On the first start of a newer
version, every instance that had a token becomes a connection of the Home Assistant plugin,
with the same name, address and token, and `homeassistant.json` is renamed to
`homeassistant.json.migrated` (delete it once the plugin works). Instances without a token had
nothing to move.

What the page did without a token now lives where it belongs:

| Before | Now |
| --- | --- |
| Status and restart of a Home Assistant container | **Docker**: the container, its logs and restart |
| Version of a Container install compared with the newest release | **Updates**: image updates for the container |
| Instances found on the network (port 8123, mDNS) | **Network map** |

The `homeassistant` setting under `[features]` is no longer used; `plugins` turns plugins on and
off.
