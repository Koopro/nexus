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


## Group linked alerts

On **Alerts**, turn on **Group explicitly linked alerts**. An active Docker container alert
can sit under an already active machine-offline alert if its exact Service Passport has a
direct dependency on that machine. Nexus does not guess by name, walk indirect links, or
group CPU, memory, disk, temperature or uptime monitor alerts. Ambiguous or missing links
remain separate. When the machine recovers or the group is turned off, any still-active
container alert appears on its own.

Grouping only changes the view. Channel delivery and the individual alert history are never
suppressed, and the total still counts individual alerts. No extra polling or background service
is needed. To mute selected uptime monitor notifications during a planned reboot, use
[quick maintenance](monitoring.md#maintenance) instead.

## Saved alert views

In **Alerts**, choose an exact machine and optionally limit the list to currently open or
recovered alerts. **Save view** lets you name the current filters and use them again on this
browser. Filters are not applied automatically on entry; the main count and alert rules
still describe the whole fleet. Recovered shows recorded recovery events, not incidents
inferred from a missing row.

Nexus saves up to 12 views per account and origin in browser storage, consisting only of
the label, status and machine ID. Views are not synced, uploaded, or included in server
backups. Removing a favorite or clearing the filters does not change alert rules,
notification delivery or the recorded history.

## Acknowledge an active alert

Operators can select **I'll handle this** so signed-in users can see who is responding.
Another operator cannot replace that claim. The operator or an administrator can release
it while the same incident is active. The acknowledgment is held in the hub's memory
for that incident, not carried across recovery or a hub restart. No rules, counters,
history, or notification delivery are changed. A stale action on a resolved or changed
incident is rejected.
