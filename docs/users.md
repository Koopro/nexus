# Users, roles and two-factor sign-in

Everyone who uses the panel gets their own account. Admins manage them under **Users**; each
person manages their own password, two-factor sign-in and sessions under **Account** (their name
at the bottom of the sidebar).

## Roles

| Role         | Can                                                                                                                                                     |
| ------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **Viewer**   | See machines, containers, logs, stacks, monitors, the dashboard and the network map. Change nothing.                                                    |
| **Operator** | Everything a viewer can, plus start/stop/update/remove containers and stacks, pull images, open container consoles, edit monitors and the dashboard, reboot. |
| **Admin**    | Everything, plus users, adding and removing machines, notification channels, registry logins, plugins and their connections, the host shell and the audit log. |

The hub checks the role on every request, including requests it forwards to other machines
(`/api/nodes/{id}/...`). The rules are in `agent/src/roles.rs`. A request with a machine's
bearer token (hub to agent, scripts) has full access as before.

Nexus refuses to delete, disable or demote the last admin who can sign in.

## Upgrading from a single password

On the first start after the update, the old panel password (set during first-run setup or as
`panel.password_hash` in nexus.toml) becomes an admin account named **`admin`**. Sign in with
user name `admin` and the same password. After that, `panel.password_hash` in nexus.toml is no
longer read; passwords live in `data_dir/users.json` (mode 0600).

## Two-factor sign-in

Under Account, **Turn on** shows a QR code for any authenticator app (Aegis, 2FAS, Google
Authenticator, 1Password, Bitwarden...). TOTP, SHA-1, 6 digits, 30 seconds; one step of clock
drift is allowed and each code works only once. After the first code Nexus shows ten recovery
codes, once. Each signs in once in place of the app.

Wrong codes count toward the same lockout as wrong passwords (5 per address, 15 minutes).
Turning 2FA on signs out your other sessions.

## Locked out

- Lost the phone: sign in with a recovery code, or ask an admin to turn off your 2FA (Users →
  ⋯ → Turn off two-factor).
- Lost the only admin account: on the hub, run

  ```sh
  sudo nexus reset-password admin   # asks for the new password on stdin
  sudo systemctl restart nexus
  ```

  This sets the password, turns off 2FA and re-enables the account, or creates it as an admin.

## Sessions

Sessions live in the hub's memory (a restart signs everyone out). Account shows where you are
signed in, with browser, address and last activity, and lets you end any of them. Changing your
password ends your other sessions; an admin setting a new password, disabling or deleting an
account ends all of that person's sessions.

## API keys

For scripts and other dashboards, admins create keys under **Users → API keys**. A key has a name, the
viewer or operator role, and an end date (at most one year). It is shown once; Nexus stores only a
fingerprint of it in `data_dir/apikeys.json`. Send it with every request:

```sh
curl -H "Authorization: Bearer nxk_..." http://nexus.local:8790/api/nodes
```

A key can never act as an admin. It also can't change accounts, sign in or open consoles. What it
changes is in the audit log under its name, and deleting it ends it at once.

## Messages on a phone or browser

Everyone can turn on messages for their own devices under **Account**; see
[Phones and browsers](monitoring.md#phones-and-browsers). Deleting or disabling an account ends them.

## Audit log

Admins see it under **Audit log**. It records sign-ins (also failed ones and recovery codes),
sign-outs, account and user changes, every opened host shell or container console, and every
change made through the API with a panel session (method, path, result). Kept in
`data_dir/audit.jsonl`; the newest 5,000 entries stay.

## API

| Endpoint                                     | Who      |
| -------------------------------------------- | -------- |
| `POST /api/auth/login` `{username, password}` → `{ok}` or `{two_factor, challenge}` | anyone |
| `POST /api/auth/login/2fa` `{challenge, code}` | anyone |
| `GET /api/auth/me`, `GET /api/account`       | signed in |
| `POST /api/account/password` `{current, new}` | signed in |
| `POST /api/account/2fa/setup` `{password}` → `{secret, uri, qr}` | signed in |
| `POST /api/account/2fa/enable` `{code}` → `{recovery_codes}` | signed in |
| `POST /api/account/2fa/disable`, `/2fa/recovery` `{password}` | signed in |
| `DELETE /api/account/sessions/{id}`, `POST /api/account/sessions/revoke-others` | signed in |
| `GET/POST /api/users`, `PUT/DELETE /api/users/{id}`, `POST /api/users/{id}/reset-2fa`, `POST /api/users/{id}/sign-out` | admin |
| `GET/POST /api/push`, `DELETE /api/push/{id}` | signed in, own devices |
| `GET/POST /api/keys`, `DELETE /api/keys/{id}` | admin    |
| `GET /api/audit?limit=&before=&user=`        | admin    |
