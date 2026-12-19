# Jellyfin health and playback

A normal Nexus HTTP monitor can check Jellyfin without a credential. Create a
`GET` monitor for the instance's [`/health` endpoint](https://jellyfin.org/docs/general/networking/monitoring/),
including its base path if it has one. Accept only HTTP `200` and leave certificate validation
enabled. This reports availability independently of the optional playback card.

## Optional playback card

1. Save that monitor and note the ID from the Nexus monitor's detail URL.
2. On the Jellyfin server create a dedicated API key under **Dashboard → API Keys**.
   Treat it like a server credential: Jellyfin's server API key is **not** a read-only token,
   although Nexus only uses it for `GET /Sessions`. Do not paste it into a monitor URL.
3. On the Nexus hub create `jellyfin-health.toml` in its configured `data_dir`
   (`/var/lib/nexus` for the default native install). Use mode `0600` and make it readable only
   by the user running Nexus. Edit the key into that file instead of passing it on the command
   line. Pair one monitor and one explicitly trusted instance:

   ```toml
   monitor_id = "0123456789ab"
   base_url = "https://jellyfin.example.net/jellyfin"
   address = "192.168.10.18"
   api_key = "REPLACE_WITH_DEDICATED_JELLYFIN_API_KEY"
   ```

   Use a trusted certificate for the configured hostname and its fixed private LAN/VPN address.
   For an HTTPS IP literal, the certificate needs to cover that IP and `address` may be omitted.
   Plain HTTP works only to the same host's loopback, e.g. `http://127.0.0.1:8096` with no
   `address`; loopback in a container refers to that container's network namespace. The key is
   never sent to redirects or via HTTP proxies.
4. Restart Nexus. Open **Monitors → your Jellyfin monitor → Jellyfin playback**, and choose
   **Measure streams** as a signed-in Nexus admin. The card appears only if the monitor checks
   the configured instance's exact `/health` URL with certificate validation enabled.

Nexus displays aggregate counts only: active playback sessions (paused and idle sessions
excluded), Direct Play, Direct Stream, Transcoding, and unknown playback methods. Playback is
a dated snapshot, not a live graph. Missing or invalid data is unavailable, not zero; it
does not mark the normal availability monitor down. The payload is processed within the hub;
titles, users, devices, and session details are neither saved nor returned to the browser.
Nothing polls playback in the background. The public status view still has no playback information.

To rotate or disable it, replace or remove the file, restart Nexus, and revoke the old key in
Jellyfin. Nexus's **Nexus settings** backup excludes this file. If you back up arbitrary paths
that contain it, protect that archive like any credential store.
