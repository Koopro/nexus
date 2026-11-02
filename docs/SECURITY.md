# Security

NEXUS is designed for a single administrator on a private host. Its boundary is the loopback binding.
It is not hardened for public exposure.

## Boundaries

- The dashboard binds to `127.0.0.1:8780`. PostgreSQL publishes no port. Only the API, worker, and
  migration job share the internal `data` network, so `web` cannot reach the database.
- The Docker socket is not mounted into any Compose service.
- Runtime containers run as `node`, with a read-only root filesystem, all capabilities dropped, and
  `no-new-privileges`. PostgreSQL keeps the capabilities its image needs at startup.
- Runtime images hold bundled JavaScript only.

## Authentication

- `NEXUS_ADMIN_PASSWORD` must be at least 32 bytes and is compared in constant time.
- Sessions are HMAC-signed with a key derived from the password plus per-process random data, last 12
  hours, and live in API memory. An API restart or a password change ends every session. Sign-out
  revokes the session server-side. Run one API replica.
- Cookies are `HttpOnly` (session), `SameSite=Strict`, host-only. Set `NEXUS_COOKIE_SECURE=true` under
  HTTPS.
- Every unsafe request needs the session-bound CSRF value in `X-Nexus-CSRF`.
- Ten failed sign-ins from one address within a minute block it for five minutes. Behind the web proxy
  all clients share one observed address, so an attacker on the host can lock out sign-in. The
  limiter is process-local.
- All routes under `/api/v1` require a session except `auth/session`, `auth/login`, and
  `backup-reports/:slug`, which has its own token. `/healthz` and `/readyz` are public, disclose no
  credentials, and are not reachable from outside the Compose networks.

**MFA is not built in.** On loopback, TOTP would add secret storage and recovery paths without moving
the boundary. Any remote access must add MFA in front of NEXUS. See
[DEPLOYMENT.md](DEPLOYMENT.md#external-access).

## Secrets

- `.env` is ignored by Git and Docker. The API and worker validate secrets at startup and report
  problems by variable name only.
- Request headers and bodies are redacted from logs.
- API responses never include passwords, tokens, or the ntfy topic. ntfy credentials reach only the
  worker.
- Component errors stored for the dashboard are fixed codes, not exception text.
- The collector and backup report tokens are separate, at least 32 bytes, and compared in constant
  time. The backup token is shared by all jobs.
- The reporter sends its token through a curl config on stdin, so it stays out of the process list.

## Web

Responses carry a Content-Security-Policy, `X-Content-Type-Options: nosniff`,
`X-Frame-Options: DENY`, `Referrer-Policy: no-referrer`, and a restrictive `Permissions-Policy`. The
CSP allows inline scripts because Next.js bootstrap needs them without a nonce setup. No third-party
origin is allowed.

## Network probes

HTTP service checks and network targets use one destination policy, enforced when saving and again at
probe time:

- Refused addresses: loopback, unspecified, link-local (including cloud metadata), multicast,
  documentation, benchmark, carrier-grade NAT, reserved ranges, and IPv4-in-IPv6 tunnel prefixes.
- Refused names: `localhost`, `*.localhost`, `*.docker.internal`, and Compose service names `api`, `db`,
  `web`, `worker`, `migrate`.
- Refused ports: 22, 2375, 2376, 3000, 3001, 5432, 6443. Common applications on 3000 and 3001 are
  caught by this too. Put them behind another port or a reverse proxy to monitor them.
- Private RFC 1918 and ULA addresses are allowed, because a homelab is the point. This is deliberate:
  an administrator can aim a probe at any private host. A Docker bridge address also falls in this
  range, and the policy cannot tell the two apart.
- Every DNS answer must pass, or the whole set is refused. The connection pins an approved address,
  which blocks rebinding. TLS verification stays on. Redirects are not followed.
- Probes are bounded: total deadline, five concurrent network probes, ten concurrent service checks,
  and 250 targets at most. TCP checks send no payload. Response bodies are not read.
- ICMP, SNMP, scanning, and vendor APIs are not implemented, and no device credential is stored.

## Collector

The collector has no network access and one authenticated read endpoint on a Unix socket. See
[COLLECTOR.md](COLLECTOR.md) for the Docker group decision: socket access is root-equivalent whatever
the code asks for.

## Backups and notifications

Report bodies are limited to 8 KiB and 60 reports per minute per observed address. Summaries are
sanitized, and notifications do not contain them. Delivery is at-least-once: a crash between ntfy
accepting and NEXUS recording can resend a message.

## Audit

Incident acknowledgement and resolution write `audit_records`. Sign-in outcomes go to API logs. The
actor name is supplied by the client. With one shared administrator it is a label, not an identity.

## Residual risks

| Risk                                                    | Handling                                                                |
| ------------------------------------------------------- | ----------------------------------------------------------------------- |
| One shared administrator, no per-user identity          | Accepted for one operator. Do not share the password                    |
| No built-in MFA                                         | Required at the access layer for any remote use                         |
| Sign-in lockout by anyone able to reach the port        | Loopback limits who can. Restarting the API clears it                   |
| Probes can reach any private address                    | By design. Administrator-only. Use egress controls for a stricter limit |
| API uses the PostgreSQL superuser role of the container | Isolated database and network. A separate role is planned (P2)          |
| Dead worker cannot send its own alert                   | Dashboard shows it. External dead-man monitoring is out of scope        |
| Historic URLs may sit in old rows and dumps             | No such rows exist unless a pre-1.0 database is upgraded. Rotate if so  |
| Docker group access for the collector                   | Explicit operator choice, documented                                    |

## Before any public exposure

Do a new threat review, put MFA and TLS in front, plan for shared-address throttling, and add egress
controls. Public exposure is not supported today.
