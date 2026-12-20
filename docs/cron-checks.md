# Optional Cronjob checks

Use **Monitoring → Cronjobs** to track jobs you already run (Cron, systemd timers,
backup scripts, or another scheduler). Nexus never schedules or executes the job.
A panel administrator creates a check, chooses how often the job should complete
and how much late-arrival grace it gets, and can select existing notification
channels. Signed-in viewers can read status. Refresh the list to load updated status.

A new check waits for its first report until creation time plus interval and
grace. Each accepted success moves the deadline based on the time Nexus received
it. A failure is an immediate error; an absent report after the deadline is marked
overdue. The next valid success resolves an error. Relevant transitions use the
existing notification channels; repeat failures or duplicate reports do not send
another alert. There is no outbound connectivity or process started by this feature
other than the already configured notification channel on a transition. A boot
re-arms the deadlines from private persisted state, checks staggered so they
do not all fire at once. After a deadline has passed, Nexus does not keep polling
that job. Retiming a healthy or waiting check starts a new timing window; a failed
or overdue check still needs a success to recover.

## Report from the job

Open the one-time setup dialog, save the separate job key to a private location,
and use the base URL with `/success` or `/failure` appended. Nexus stores only a
digest of the job key. A key can report for only one check; it is not a session,
machine token, or admin credential. Replacing the key invalidates the old one.
Removing a check also invalidates its key without stopping the actual job.

On the existing job's completion (not at its start), send an empty authenticated
POST with the completion time in Unix seconds. This example assumes the base URL is
already in `NEXUS_CRON_URL`, the key is read from a private file into
`NEXUS_CRON_TOKEN`, and `result` is set to `success` or `failure` by the job.

```sh
{
  printf 'Authorization: Bearer %s\n' "$NEXUS_CRON_TOKEN"
  printf 'X-Nexus-Run-At: %s\n' "$(date +%s)"
} | curl --silent --show-error --fail --max-time 10 --request POST \
      --header @- "$NEXUS_CRON_URL/$result"
```

Use a correctly clock-synchronized machine. Repeating the same timestamp is
idempotent and does not advance the deadline; older reports and large clock skew
are refused. A check can accept a new report at most every five seconds. The
request must not contain a query string, body, stdout, or logs. Keep your key out
of shell history, debug output and URL parameters. Restrict the hub to your LAN
or VPN and use HTTPS to carry the Authorization header. An alert records a missing
completion signal or a job-reported failure, not proof of the underlying cause.
