# Uptime monitoring

The hub checks services around the clock and alerts you when one goes down. Open **Monitors** in
the panel.

## Checks

| Type      | Up when                                                                 |
| --------- | ----------------------------------------------------------------------- |
| HTTP      | the URL answers with an accepted status (default 200-299); optionally the page contains (or must not contain) a keyword. HTTPS certificates are checked, with a warning before they expire. |
| TCP port  | the port accepts a connection.                                          |
| Ping      | the host answers one ICMP echo. Uses the system `ping` (iputils or busybox; busybox ping is in the Docker image). |
| DNS       | the name has records of the chosen type, optionally an expected value, through the system resolver or a given server. |
| Container | the container runs and is not unhealthy, on any machine of the hub.     |

Each monitor has an interval (20 s to 24 h), a timeout and a number of retries: failed checks in a
row that stay "retrying" before the monitor counts as down and alerts go out.

## Alerts

Notification channels: ntfy, Discord, Telegram, Gotify, email (SMTP with STARTTLS, TLS or none)
and webhooks (JSON POST). Alerts go out when a monitor goes down, when it is up again (with how
long it was down), and when a certificate gets close to expiring. "Send test" checks a channel.
Tokens, passwords and webhook URLs are stored in `data_dir/monitoring.json` (mode 0600) and are
never sent back to the browser.

## Maintenance

One-off windows (start and end) or weekly ones (weekdays, start time, duration, in the browser's
time zone when saved). During a window no alerts go out and failures don't count against uptime.

## Status pages

`/status/<address>` shows the chosen monitors without sign-in: name, state, 30-day uptime and a
bar per day. Addresses, URLs and error messages are not shown. If `allow_from` is set in
nexus.toml, only those networks can open the page too; put the hub behind a reverse proxy to
publish a page while keeping the panel private.

## Storage

History lives in `data_dir/monitoring/<id>.jsonl` (one line per check) and `<id>.events.jsonl`
(status changes), kept for 30 days. A monitor checked every minute needs about 1 MB for that.

## Coming from Uptime Kuma

Nexus has no importer yet. Re-create monitors in the panel; the types and options map one to one
for HTTP, keyword, TCP, ping, DNS and Docker.
