# Configuration and security

See [`deploy/nexus.example.toml`](../deploy/nexus.example.toml). Useful commands:

```sh
nexus gen-token            # new agent token
nexus hash-password        # reads a password on stdin, prints the hash for panel.password_hash
nexus reset-password anna  # locked out: new password from stdin, 2FA off (restart after)
nexus --config ./nexus.toml serve
```

Features that can change the machine are opt-in per node:

```toml
[features]
docker = true             # containers: list, start, stop, restart, logs
docker_manage = true      # create and edit containers, stacks, images, volumes, networks
container_exec = true     # consoles inside containers
host_shell = false        # shell on the host
power = false             # reboot / shutdown
backup = true             # backups and restores (see backups.md)
services = false          # list systemd services and restart them (see alerts.md)
plugins = true            # plugins such as Home Assistant and Jellyfin (see plugins.md)
database_browser = false  # hub only: PostgreSQL/MongoDB record browser (see databases.md)
restore_drill = false     # hub only: isolated database restore drill (see restore-drill.md)
```

## The name on your network

The hub answers to **http://nexus.local:8790** by itself (mDNS), so nobody needs its IP address.
When another machine already has that name, it takes `nexus-2.local` and so on;
`sudo nexusctl status` shows which. Set your own with `local_name = "home"` under `[panel]`, or
turn it off with `local_name = ""`. The name works inside one network only, and not through a VPN.
In a Docker container it needs host networking, as in the supplied `compose.yaml`.

## Security

Nexus can run commands on your machines, so treat it like SSH:

- Keep it on your LAN or behind a VPN such as Tailscale or WireGuard. Do not port-forward it.
- Agent-to-agent traffic is plain HTTP on your LAN by default. Put an HTTPS reverse proxy in front
  if the network is not trusted, and set `secure_cookies = true` on the hub (it is also set
  automatically when the proxy sends `X-Forwarded-Proto: https`). The proxy must pass the
  original `Host` header through (Caddy does by default; nginx needs `proxy_set_header Host $host`).
- On agents, set `allow_from` to the hub's address so only the hub can talk to them, for example
  `allow_from = ["192.168.1.10"]`. On the hub, set it to your LAN or VPN range. Loopback always works.
- Each node has its own token. Every person has their own account with a role (viewer, operator,
  admin) and can turn on two-factor sign-in (TOTP) with one-time recovery codes. Passwords are
  stored as Argon2 hashes. Sessions are HttpOnly, SameSite=Strict cookies, and each person can see
  and end theirs. Sign-ins and every change are kept in an audit log.
- Changes and consoles made with a session cookie must come from the panel's own origin, so other
  web apps on the same machine or domain cannot use your session (no CSRF, no cross-site
  WebSocket hijacking). Other hubs use the bearer token instead. Scripts use an
  [API key](users.md#api-keys): it has the viewer or operator role and an end date.
- Five wrong passwords from one address lock that address out for 15 minutes.
- The panel is served with a strict Content-Security-Policy (only its own scripts run), and API
  answers, including anything a node sends back through the hub, can never run as a page.
- The service runs as root by default so it can reach Docker and power control. The host shell is
  therefore a root shell; leave `host_shell` off unless you want that. Access to the Docker
  socket is root-equivalent too, so anyone with the panel password or an agent token effectively
  has root on that machine. Use a long panel password and keep `nexus.toml` private.

For development with `pnpm dev`, add `allowed_origins = ["http://localhost:3000"]` under `[panel]`
in your dev config, since the dev server runs on a different origin.
