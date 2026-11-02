#!/usr/bin/env bash
# Reports one backup event to NEXUS. It only reports; it never runs or changes a backup.
#
#   nexus-backup-report.sh <job-slug> <attempt-key> <running|success|failure> <started-at> [summary]
#
# Environment:
#   NEXUS_URL                  NEXUS web address, for example http://127.0.0.1:8780
#   NEXUS_BACKUP_REPORT_TOKEN  Report token. Set NEXUS_BACKUP_REPORT_TOKEN_FILE to read it from a file.
#   NEXUS_REPORT_ATTEMPTS      Delivery attempts before giving up. Default 5.
#
# <started-at> must stay the same for every report of one run, in UTC: 2026-01-01T01:00:00Z
#
# Exit codes: 0 recorded, 1 rejected or undeliverable, 2 usage or configuration error.
# Make a report failure visible, but do not let it fail the backup itself:
#   nexus-backup-report.sh nightly "$run" success "$started" || logger -t backup "report undelivered"
set -euo pipefail

usage() {
  sed -n '2,16p' "$0" | sed 's/^# \{0,1\}//' >&2
  exit 2
}

[ "$#" -ge 4 ] && [ "$#" -le 5 ] || usage
job=$1
attempt=$2
status=$3
started=$4
summary=${5:-}

case "$status" in running | success | failure) ;; *) usage ;; esac
if [ -n "${NEXUS_BACKUP_REPORT_TOKEN_FILE:-}" ]; then
  NEXUS_BACKUP_REPORT_TOKEN=$(cat "$NEXUS_BACKUP_REPORT_TOKEN_FILE")
fi
if [ -z "${NEXUS_URL:-}" ] || [ -z "${NEXUS_BACKUP_REPORT_TOKEN:-}" ]; then
  echo "NEXUS_URL and a report token are required" >&2
  exit 2
fi

json_escape() {
  printf '%s' "$1" | sed -e 's/\\/\\\\/g' -e 's/"/\\"/g' | tr -d '\000-\037'
}

now=$(date -u +%Y-%m-%dT%H:%M:%SZ)
completion=""
if [ "$status" != "running" ]; then completion="\"completedAt\": \"$now\","; fi
# A stable ID makes a repeated report of the same state idempotent on the NEXUS side.
event_id="$job.$attempt.$status"
# A repeat must be byte-identical, so the first time for this event is kept even across a lost
# response. The directory is private because the shared temporary directory is writable by others.
state_dir="${NEXUS_REPORT_STATE_DIR:-${TMPDIR:-/tmp}/nexus-report-$(id -u)}"
[ -d "$state_dir" ] || mkdir -m 700 "$state_dir"
if [ ! -O "$state_dir" ]; then
  echo "Report state directory is not owned by this user" >&2
  exit 2
fi
state_file="$state_dir/$(printf '%s' "$event_id" | tr -c 'A-Za-z0-9._-' '_')"
if [ -f "$state_file" ]; then
  now=$(cat "$state_file")
  if [ "$status" != "running" ]; then completion="\"completedAt\": \"$now\","; fi
else
  printf '%s' "$now" >"$state_file"
fi

body=$(
  cat <<JSON
{
  "eventId": "$(json_escape "$event_id")",
  "attemptKey": "$(json_escape "$attempt")",
  "status": "$status",
  "startedAt": "$started",
  $completion
  "eventAt": "$now",
  "summary": "$(json_escape "$summary")"
}
JSON
)

# The token travels in a curl config on stdin, so it never appears in the process list.
send() {
  printf 'header = "X-Nexus-Backup-Token: %s"\n' "$NEXUS_BACKUP_REPORT_TOKEN" |
    curl --silent --show-error --max-time 15 --config - \
      --output /dev/null --write-out '%{http_code}' \
      --header 'Content-Type: application/json' \
      --data-binary "$body" \
      "$NEXUS_URL/api/v1/backup-reports/$job"
}

attempts=${NEXUS_REPORT_ATTEMPTS:-5}
delay=2
for try in $(seq 1 "$attempts"); do
  code=$(send) || code=000
  case "$code" in
    202)
      echo "Report recorded"
      exit 0
      ;;
    200)
      echo "Report already recorded"
      exit 0
      ;;
    000 | 429 | 5??)
      echo "Delivery attempt $try of $attempts failed (HTTP $code)" >&2
      [ "$try" -lt "$attempts" ] && sleep "$delay"
      delay=$((delay * 2))
      ;;
    *)
      echo "Report rejected (HTTP $code)" >&2
      exit 1
      ;;
  esac
done
echo "Report undelivered after $attempts attempts" >&2
exit 1
