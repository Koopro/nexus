# Security

- Never put secrets in Git. `.env` is ignored; use a randomly generated database password for deployments.
- The dashboard is bound to `127.0.0.1:8780`; it is not public and no authentication claim is made for this MVP.
- PostgreSQL is only reachable on the internal `nexus` Compose network. No Docker socket is mounted.
- Health URLs are explicitly configured, only HTTP/HTTPS schemes are accepted, requests have an 8-second timeout, and response bodies are not stored.
- Administrative acknowledgement actions create audit records. Ntfy topics are configured through environment variables and are never returned by API endpoints.
- Before a public deployment, add authentication/authorization, TLS termination, secret management, a URL egress policy, retention policy, and a threat review.
