# Plugins

Plugins let you use other apps from Nexus without opening their own dashboards: see what a
Jellyfin server is doing, start a library scan or a scheduled task, stop a stream, change its
transcoding settings.

A plugin is a **package**: one JSON file that describes which pages Nexus shows, which buttons
it offers and which settings it may edit, as requests to the app's own API. A package holds no
code. Nexus never runs anything from it; it only ever sends the requests the package lists, to
the one address you connect, and only those an admin approved.

Plugins that ship with Nexus: **Home Assistant** and **Jellyfin**.

## Using a plugin

1. **Plugins → Connect** next to the plugin (admins). With several machines, first pick the
   machine that should talk to the app: its token stays on that machine.
2. **Review.** Nexus shows what the plugin reads and every action and settings form it can use,
   with the exact request (`POST /Library/Refresh`) and who may use it. Untick anything it
   should not do. You install exactly what you reviewed: the SHA-256 of the package is checked.
3. **Connect.** Enter the app's address as that machine reaches it (`http://192.168.1.10:8096`)
   and its token. Nexus checks the token with one read request before it saves anything.
   *Only read* shows the pages but no buttons and no settings.

The connection page has a tab per plugin page. Data is fetched while the page is open (every
15 s); nothing runs in the background.

| Who | Can |
| --- | --- |
| Viewer | see the pages |
| Operator | press buttons marked *changes* (scan, run a task, stop a stream) |
| Admin | everything else: install, connect, settings forms, buttons marked *admin* (restart) |

Admins can turn single actions off or make a *changes* action admin-only under **Actions** on
the plugins page. Every action and saved form lands in the audit log.

### Settings forms

A form loads the app's current settings, you change fields, Nexus shows the change (old → new),
and only then sends it. It reads the whole settings object again right before saving, changes
only the fields of the form and sends the object back, so settings that the form doesn't show
are kept as they are.

### Home Assistant

Status, updates, backups, lights and switches, automations, sensors, the log and the core
settings. See [Home Assistant](homeassistant.md), including how the built-in page of earlier
versions moves into the plugin.

### Jellyfin

Create an API key in Jellyfin (**Dashboard → API Keys → +**). Jellyfin keys have admin rights in
Jellyfin; Nexus only uses the actions you approve.

| Page | Shows | Actions |
| --- | --- | --- |
| Server | name, version, update available, restart needed, streams by method (counts only) | scan all libraries, restart server (admin), general settings, transcoding settings |
| Playback | devices playing: device, app, method, paused (no titles, no user names) | stop, send a message |
| Libraries | libraries, type, scan progress | scan all libraries |
| Scheduled tasks | task, category, state, last run, result | run now |
| Users | user, admin, disabled, last active | – |

**Coming from the playback card:** on the first start of this version, `jellyfin-health.toml` becomes
a connection of the Jellyfin plugin with the same address and key, set to *Only read* (the card
could only read). The file is renamed to `jellyfin-health.toml.migrated`; delete it once the plugin
works. Turn off *Only read* under **Connection** to use the buttons. Your Jellyfin `/health`
monitor stays a normal monitor.

## Security

- **No code.** A package is data. Unknown fields are refused, so a package written for a newer
  format never runs with parts silently ignored.
- **One address.** Requests go only to the connection's address. The name is resolved by Nexus,
  each address is checked and the connection is pinned to those addresses (no DNS rebinding).
  A connection saved with a LAN address stays a LAN connection and the reverse; link-local and
  cloud metadata addresses (169.254.x.x) are never reached. Redirects are not followed, and no
  proxy is used for LAN addresses.
- **Encrypted, or knowingly not.** Over the internet only `https://`. `http://` works only for LAN
  addresses, after an admin ticked *send the token unencrypted*.
- **Listed requests only.** Paths are fixed in the package; values that go into a path are
  checked by kind (`id`: letters, digits, `-`, `_`; `entity_id`: `domain.object_id`; `number`
  within its limits) so nothing like `../` or `?` gets through. Free text only goes into JSON
  bodies.
- **Tokens stay put.** Stored in `data_dir/plugins.json` (mode 0600) on the machine that talks to
  the app, sent only in the header the package names, never back to a browser. Changing the
  address needs the token again, so a stolen panel session can't send it elsewhere. The *Nexus
  settings* backup leaves `plugins.json` out.
- **Nothing runs in the panel.** Pages are plain values (text, numbers, yes/no) shown with text
  bindings. Only scalars of an answer leave the machine; objects, titles and lists that the
  package doesn't name stay there.
- **Approved means unchanged.** The package text and its SHA-256 are stored at install. A
  package changed on disk stays off. An update shows which actions and forms are new or changed
  (marked *new*) before you approve it.
- **Official vs. file.** Plugins that ship with Nexus are part of the signed release. A package
  installed from a file is marked *not checked*; it is held to all the rules above all the same.

Turn plugins off on a machine with `plugins = false` under `[features]`.

## Writing a plugin

A package is a JSON file of at most 128 KB. Install it with **Plugins → Install from file**.
Labels are a string or one per language: `{"en": "Restart", "de": "Neu starten"}`.

```json
{
  "id": "my-app",
  "name": "My App",
  "version": "1.0.0",
  "api": 1,
  "author": "You",
  "homepage": "https://example.com",
  "icon": "puzzle",
  "description": { "en": "What it does", "de": "Was es tut" },
  "connection": {
    "default_port": 8080,
    "auth": { "header": "Authorization", "value": "Bearer {secret}", "label": "API token", "help": "Where to find it" },
    "test": "/api/status"
  },
  "pages": [ { "id": "main", "title": "Status", "blocks": [ ... ] } ],
  "actions": { "restart": { ... } },
  "forms": { "general": { ... } }
}
```

| Key | Meaning |
| --- | --- |
| `id` | 1–40 characters: lowercase letters, digits, `-`, `_`. Stays the same across versions. Ids of official plugins are taken. |
| `api` | Package format, `1`. |
| `connection.auth` | `header` is `Authorization` or an `X-` header; `value` contains `{secret}` once. The token may only contain printable characters without `"` and `\`. |
| `connection.test` | GET path that must answer 2xx with the token before a connection is saved. |
| `connection.protocol` | Optional: a WebSocket API Nexus knows, for `ws:` reads and `WS` requests. Only `home-assistant` (`/api/websocket`, `auth` with the token, one command, one `result`). |
| `icon` | A Lucide name from the panel's set (`clapperboard`, `house`, `lightbulb`, …); others show a puzzle piece. |

Paths start with `/` and are below the address the admin enters. GET paths are fixed (a query
like `/Items?Recursive=true` is fine); action paths may contain `{param}`. With a `protocol`, a
block or form can also read with `"get": "ws:backup/info"`: one WebSocket command of that type.

### Blocks

| `type` | Keys | Shows |
| --- | --- | --- |
| `stats` | `get`, `items: [field]`, `title?` | values of one answer as tiles |
| `table` | `get`, `items?` (pointer to the array, default: the answer), `filter?`, `columns: [field]`, `row_actions?`, `empty?`, `title?` | one row per item, buttons per row |
| `counts` | `get`, `items?`, `filter?`, `group` (pointer), `total` (label), `labels: {value: label}`, `title?` | how many items have each value; values not in `labels` count as "other". Only the counts leave the machine. |
| `log` | `get`, `lines` (1–500), `title?` | the last lines of a text answer, without colours or control characters |
| `buttons` | `actions: [id]` | buttons for actions whose parameters a person types |
| `form` | `form` | a link to a settings form |

A **field** is `{ "label", "field": "/JSON/pointer", "format": "text|number|bool|bytes|datetime", "warn_if": value }`.
`warn_if` shows the value as a warning when it equals that value.

A **filter** is `{ "field": "/pointer", "equals": value }`, `{ "field", "exists": true|false }` or
`{ "field", "prefix": "light." }`; all filters of a block must match.

A **row action** is `{ "action": "id", "params": { "param": "/pointer/in/the/row" } }`. Parameters
the row doesn't give must have a `label`: the panel asks for them.

### Actions

```json
"send_message": {
  "label": { "en": "Send message", "de": "Nachricht senden" },
  "icon": "message-square",
  "risk": "change",
  "confirm": "Send it?",
  "request": { "method": "POST", "path": "/Sessions/{id}/Message", "body": { "Text": "{text}", "TimeoutMs": 10000 } },
  "params": {
    "id": { "kind": "id" },
    "text": { "kind": "text", "label": "Message", "max_len": 200 }
  }
}
```

- `risk`: `change` (operators and admins) or `admin` (admins, always asks first).
- `method`: `POST`, `PUT` or `DELETE`. Reads are pages, not actions. With a `protocol`, `WS`
  sends one WebSocket command: `path` is its type (`backup/generate`), `body` its other fields.
- `params`: every parameter is used in the path or body, and every placeholder has a parameter.
  Kinds: `id`, `entity_id`, `number` (`min`, `max`), `bool`, `text` (`max_len`, default 500, JSON
  body only). In a body, a string that is exactly `"{name}"` becomes the value with its type.

### Forms

```json
"general": {
  "title": "General settings",
  "help": "Optional hint",
  "load": "/System/Configuration",
  "save": { "method": "POST", "path": "/System/Configuration" },
  "fields": [
    { "field": "/ServerName", "label": "Server name", "type": "text" },
    { "field": "/MaxResumePct", "label": "Watched after (%)", "type": "number", "min": 1, "max": 100 },
    { "field": "/Mode", "label": "Mode", "type": "select", "options": [ { "value": "a", "label": "A" } ] }
  ]
}
```

Types: `bool`, `number` (`min`, `max`), `text`, `select` (`options`). The save request has no
body of its own: Nexus sends the loaded object with the changed fields. A `WS` save instead sends
the command with only the changed fields (top-level fields only). Forms are admin-only.

### Checking a package

Install it on a test machine: Nexus refuses a package with the exact reason (`action restart:
bad path /api/../x`). The official packages in [`agent/plugins/`](../agent/plugins) are complete
examples.
