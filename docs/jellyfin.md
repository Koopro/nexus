# Jellyfin

Jellyfin is a [plugin](plugins.md#jellyfin): server status, streams by method, libraries,
scheduled tasks, users, and the general and transcoding settings, with buttons to scan
libraries, run tasks, stop a stream, send a message and restart the server.

**Health:** a normal Nexus HTTP monitor checks Jellyfin without a token. Create a `GET` monitor
for the instance's [`/health` endpoint](https://jellyfin.org/docs/general/networking/monitoring/),
including its base path if it has one, accept only HTTP `200` and leave certificate validation on.

**The old playback card** (`jellyfin-health.toml`) is gone. Its address and key become a
read-only connection of the Jellyfin plugin on the first start; see
[Coming from the playback card](plugins.md#jellyfin).
