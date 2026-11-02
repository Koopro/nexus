# Backup reporting

NEXUS observes backups. It never runs, schedules, moves, or restores them. A backup workflow tells
NEXUS how a run went, and NEXUS raises an incident when a run fails or a report stops arriving.

## Setup

1. In **Backups**, add a job with a stable slug. Set an expected interval so NEXUS can detect a missed
   run. Without one, overdue detection stays off.
2. Generate a token, set `NEXUS_BACKUP_REPORT_TOKEN` in NEXUS `.env`, and apply:

   ```sh
   openssl rand -hex 32
   docker compose -p nexus up -d --wait
   ```

3. Store the same token on the machine that runs the backup, readable only by the backup user:

   ```sh
   install -m 600 /dev/null ~/.config/nexus-report-token
   printf '%s' "$TOKEN" > ~/.config/nexus-report-token
   ```

Pointing a real backup workflow at NEXUS is a change to that workflow and needs your approval.

## Using the reporter

[scripts/nexus-backup-report.sh](../scripts/nexus-backup-report.sh) needs bash and curl. It retries
transient failures with backoff, keeps the token off the command line, and exits non-zero if the report
could not be delivered.

```sh
export NEXUS_URL=http://127.0.0.1:8780
export NEXUS_BACKUP_REPORT_TOKEN_FILE=~/.config/nexus-report-token

run="nightly-$(date -u +%Y%m%d)"
started=$(date -u +%Y-%m-%dT%H:%M:%SZ)
nexus-backup-report.sh nightly "$run" running "$started" || true

if /usr/local/bin/my-existing-backup; then
  nexus-backup-report.sh nightly "$run" success "$started" "Nightly completed" \
    || logger -t backup "NEXUS report undelivered"
else
  nexus-backup-report.sh nightly "$run" failure "$started" "Backup exited non-zero" \
    || logger -t backup "NEXUS report undelivered"
fi
```

The `||` handling matters: a NEXUS outage must not fail the backup itself. An undelivered report
appears as an overdue or stale job, not as a false success.

NEXUS listens on loopback, so run the reporter on the same host, or reach it through a tunnel you
have reviewed. Do not publish the port to make reports work.

## Rules

- One run uses one `attemptKey` and one `startedAt` for all its reports.
- Repeating a report is safe. The script reuses the event ID and timestamp, and NEXUS answers
  "already recorded". It keeps this state in `NEXUS_REPORT_STATE_DIR`, by default a private directory
  under the system temporary directory.
- `summary` should be short and non-sensitive. URLs, paths, and credential-like values are stripped,
  and summaries never appear in notifications.

## API

```
POST /api/v1/backup-reports/<job-slug>
X-Nexus-Backup-Token: <token>
Content-Type: application/json

{
  "eventId": "nightly.2026-01-01.success",
  "attemptKey": "nightly-20260101",
  "status": "success",
  "startedAt": "2026-01-01T01:00:00Z",
  "completedAt": "2026-01-01T01:02:00Z",
  "eventAt": "2026-01-01T01:02:00Z",
  "durationSeconds": 120,
  "sizeBytes": 1024,
  "summary": "Example"
}
```

| Response | Meaning                                                        | Retry?          |
| -------- | -------------------------------------------------------------- | --------------- |
| 202      | Recorded                                                       | No              |
| 200      | Duplicate of a recorded event                                  | No              |
| 400      | Invalid report                                                 | No              |
| 401      | Wrong token                                                    | No              |
| 404, 409 | Unknown job, disabled job, or reused ID with different content | No              |
| 429      | Rate limited (60 per minute)                                   | Yes, after 60 s |
| 503      | Reporting token not configured                                 | Yes             |

## What the states mean

| State            | Meaning                                                              | Incident |
| ---------------- | -------------------------------------------------------------------- | -------- |
| Unknown          | No report has ever arrived. This does not prove the backup failed.   | None     |
| Running          | A run started. It does not clear an earlier failure.                 | None     |
| Failure          | The last finished run failed. Clears only when a later run succeeds. | Critical |
| Overdue          | No success within expected interval plus grace.                      | Warning  |
| Stale            | No report at all within the stale threshold.                         | Warning  |
| Running too long | A run exceeded its configured timeout.                               | Warning  |

Failure and overdue also send notifications. An old run reported late cannot replace newer status.

NEXUS verifies only that a report arrived. It does not check that the backup can be restored.
