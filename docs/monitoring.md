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
never sent back to the browser. The [language](alerts.md#language-of-the-messages) is one setting for
all of them.

### Phones and browsers

Nexus can send straight to a phone or browser, also while it is closed, without an extra app or
account. Open Nexus on that device, go to **Account** and turn on **Messages on this device**. The
first time, this adds a channel *Phones and browsers* that alert rules and monitors can use like any
other. It sends to every device that was turned on.

Browsers allow this only over https. With Tailscale you get an https address for your own devices:

```sh
sudo tailscale serve --bg 8790
```

Run it on the hub and open the address it prints. On an iPhone or iPad, first add Nexus to the home
screen (Share, Add to Home Screen) and open it from there.

The message travels through the push service of the browser's maker (Google, Mozilla, Apple or
Microsoft). The text is encrypted for the one device, so that service can't read it. Devices and the
hub's key are in `data_dir/push.json` (mode 0600). The hub needs internet access for this.

## Maintenance

For a reboot now, open **Monitors → Maintenance → Mute for maintenance**. Pick the exact
monitors and a duration (15, 30, 60 or 120 minutes in the panel). It mutes only the selected
monitors' external outage and recovery notifications. Checks, uptime, history, status pages
and certificate warnings continue unchanged. Machine and container rules under **Alerts**
are not affected. Starting or ending a window requires the existing Operator role.

If an outage starts and recovers during this window, no transition is sent. If it is still
down when the next regular check finishes after expiry or **End now**, one outage notification
is sent; an outage already announced before maintenance is not announced again. Overlapping
windows keep the monitor muted until all have ended. This is best-effort delivery through the
configured channel, not a notification queue. The window and a deferred notification survive
an ordinary hub restart. No extra poll, worker or external service is needed.

**Plan maintenance** is the existing alternative, with one-off start/end or weekly (weekdays,
start time, duration and the browser's UTC offset at save). It also excludes downtime from
uptime reporting. Existing planned windows keep their original behavior.

## Status pages

`/status/<address>` shows the chosen monitors without sign-in: name, state, 30-day uptime and a
bar per day. Addresses, URLs and error messages are not shown. If `allow_from` is set in
nexus.toml, only those networks can open the page too; put the hub behind a reverse proxy to
publish a page while keeping the panel private.

## Storage

History lives in `data_dir/monitoring/<id>.jsonl` (one line per check) and `<id>.events.jsonl`
(status changes), kept for 30 days. A monitor checked every minute needs about 1 MB for that.

## Coming from Uptime Kuma

**Monitors → Import from Uptime Kuma** (on a computer) reads what you give it in the browser, lists
what it found and adds what you choose.

- **Version 1:** in Uptime Kuma, open *Settings → Backup → Export* and choose the file.
- **Version 2** has no export. Open its address with `/metrics` at the end and paste the text. It
  contains only name, type and address, so check intervals and keywords afterwards.

HTTP, keyword, TCP, ping, DNS and Docker checks are taken over. Checks with a login, headers or a
body, *upside down* checks and types Nexus doesn't have are listed with the reason. Push monitors
become a [Cronjob check](cron-checks.md) by hand. History, status pages, notification channels and
passwords are not taken over.

## Watch a Nexus hub from a second hub

The main hub cannot deliver its own outage alert. On an **already set-up Nexus hub on a
different machine**, open **Monitors → Add monitor → Watch another Nexus hub**. Enter the
main hub's private LAN or VPN address. Apply the preset, choose the second hub's notification
channel, run **Test** to check reachability, then add the monitor. No monitor is created just
by opening or applying the preset. The monitor detail on the second hub shows recent checks,
their timing and the outage history. Use **Notifications → Send test** there to test delivery
without stopping either hub.

The preset is a normal HTTP GET to the main hub's existing `/api/setup` route. It needs HTTP
200 and the small Nexus setup response marker, not a password or API token. The unauthenticated
response only reports whether initial setup is needed. It checks hub reachability, not the
health of its agents or whether an admin can still sign in. The default is one check per
minute, a five-second timeout and two retries: only the **third consecutive failure** is
an outage. The receiving hub sends one down alert and one recovery alert when the hub
answers the check again. No additional workers or permissions are required.

Keep both hubs on a trusted LAN or VPN and keep their panels private. If the main hub
restricts inbound traffic, make sure the watcher is already allowed; do not expose the
panel to the Internet or disable TLS verification. Use a direct private address when possible;
if you already use a reverse proxy, it must not cache `/api/setup`. The preset rejects obvious same-host
and loopback addresses, but DNS aliases are not proof of independence. A shared physical
host, power supply, network path or alert destination can take out both hubs. Use a
notification channel that stays reachable if the main hub is unavailable.

Development smoke: `python3 scripts/smoke-hub-heartbeat.py /path/to/nexus` uses two real
loopback-bound Nexus processes with separate state and a synthetic local webhook. They
are separate processes, not separate physical hosts. Network discovery and update checks are disabled.
