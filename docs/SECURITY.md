# Security

- Never put secrets in Git. `.env` is ignored; use a randomly generated database password for deployments.
- The dashboard is bound to `127.0.0.1:8780`; it is not public and no authentication claim is made for this MVP.
- PostgreSQL is only reachable on the internal `nexus` Compose network. No Docker socket is mounted.
- Health URLs are explicitly configured, only HTTP/HTTPS schemes are accepted, requests have an 8-second timeout, and response bodies are not stored.
- Administrative acknowledgement actions create audit records. Ntfy topics are configured through environment variables and are never returned by API endpoints.
- Docker monitoring is opt-in through the separate host collector. A Docker socket is effectively root-equivalent, even for a process that only sends GET requests; the collector code allow-lists only container-list and container-inspect paths but cannot constrain a compromised process with direct socket access. Prefer a host socket proxy restricted to those read-only endpoints and a dedicated proxy socket group. If direct access is unavoidable, grant it only to a dedicated collector account on the monitored host and treat that account as privileged. The socket is never mounted into the web app, API, or default Compose stack.
- The collector binds to `127.0.0.1` by default, authenticates snapshots with a bearer token, and does not follow worker-side redirects. Keep the token secret and configure only a reviewed private route; never expose the collector publicly. Host metrics are collected by a separate Ubuntu host process because an ordinary container would see its own namespaces.
- The worker allows collector URLs over HTTP only for loopback addresses and requires HTTPS for remote hosts. Do not disable TLS verification or route the bearer token over an untrusted network.
- Before a public deployment, add authentication/authorization, TLS termination, secret management, a URL egress policy, retention policy, and a threat review.
