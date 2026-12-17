# Device alerts

Nexus can tell you when something is wrong with a machine, not only with a service:

| Rule                           | Fires when                                                   | Default            |
| ------------------------------ | ------------------------------------------------------------ | ------------------ |
| CPU load                       | average CPU use stays above the limit                        | 90 % for 5 min     |
| Memory                         | used memory (without cache) stays above the limit            | 90 % for 5 min     |
| Disk space                     | a disk is fuller than the limit (disks under 1 GB are skipped unless named) | 90 %, right away |
| Temperature                    | the hottest sensor (on a Pi: the CPU) is above the limit     | 80 °C for 2 min    |
| Machine offline                | the hub can't reach a machine it reached before              | 2 min              |
| Container stopped or unhealthy | a container that was running stops, or its health check fails | 1 min             |

Open **Alerts** in the sidebar to see active alerts, change the rules and read the recent history.
The sidebar shows a red count while alerts are active.

- Checks run on the hub every 30 seconds, for every machine (or only the ones a rule names).
- Alerts go to the same channels as uptime monitors (ntfy, Discord, Telegram, Gotify, email,
  webhook). Set channels up under **Monitors → Notifications**. A rule without channels only shows
  in the panel. New hubs start with the rules above, sent to channels marked "use for new monitors".
- A message goes out once when a problem starts and once when it ends ("back to normal"). Set
  **Repeat every** to be reminded while it lasts.
- A value has to drop 5 points below the limit before the alert ends, so a disk at 89-90 % doesn't
  send a message every half minute.
- Disks, sensors and containers can be narrowed with a filter: comma-separated names, `*` matches
  anything (`/, /mnt/data` or `jellyfin, *-db`).
- Webhooks get `"event": "device_alert"` or `"device_resolved"` and `"monitor": { "type": "device" }`.

Rules are stored in `data_dir/alerts.json`, the history in `data_dir/alerts-events.jsonl`
(last 300 entries). A container that was already stopped when the hub started only alerts once it
has been seen running.
