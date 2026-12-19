# Redacted diagnostic summary

Open a machine's **Dashboard → Diagnostics export**. Review the JSON preview
before clicking **Download JSON**. The download is exactly the preview, saved
locally under the generic name `nexus-diagnostic-summary.json`. Nexus does not
send, upload, or copy it to the clipboard.

The summary reads the selected machine's existing authenticated information
route on opening or retry. It contains only the observed reachability,
recognized Nexus and Docker versions and Docker API version, an allowlisted
CPU architecture, and true/false flags for known Nexus features. An unreachable
machine reports `unavailable`; unrecognized or missing details are `null`.
Missing Docker details are `unknown`, not evidence that Docker is down.

The export does not contain host, machine or user names; URLs, IP or MAC
addresses; unique IDs; environment variables; logs; paths; process or container
names; or credentials. Unknown fields and free-form values are not copied.
Existing access checks still apply; the summary adds no new route or permission.
