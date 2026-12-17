#!/usr/bin/env sh
# Installs Nexus on this Linux machine as a systemd service.
#
#   sudo ./scripts/install.sh agent   # a node the hub controls (Raspberry Pi, NAS)
#   sudo ./scripts/install.sh hub     # the machine that also serves the web panel
#
# For an agent, the panel's "Add a machine" guide hands you a command with a token it made,
# passed as NEXUS_AGENT_TOKEN, so you don't have to copy a token back. A hub asks for no
# password here: you choose it in the browser with the setup code printed at the end.
#
# Expects the binary at agent/target/release/nexus and, for a hub, the panel build
# at panel/.output/public. See README.md for how to build them.
set -eu

MODE="${1:-}"
case "$MODE" in
  agent|hub) ;;
  *) echo "usage: sudo $0 agent|hub" >&2; exit 2 ;;
esac
[ "$(id -u)" -eq 0 ] || { echo "run as root (sudo)" >&2; exit 1; }

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
BIN="$ROOT/agent/target/release/nexus"
[ -x "$BIN" ] || { echo "missing $BIN; build it first: cd agent && cargo build --release" >&2; exit 1; }

install -m 0755 "$BIN" /usr/local/bin/nexus
install -d -m 0755 /etc/nexus /var/lib/nexus

if [ "$MODE" = hub ]; then
  PANEL="$ROOT/panel/.output/public"
  [ -f "$PANEL/index.html" ] || { echo "missing $PANEL; build it first: cd panel && pnpm install && pnpm build" >&2; exit 1; }
  rm -rf /usr/share/nexus/panel
  install -d /usr/share/nexus
  cp -r "$PANEL" /usr/share/nexus/panel
fi

CONF=/etc/nexus/nexus.toml
if [ -f "$CONF" ]; then
  echo "Keeping existing $CONF"
else
  TOKEN="${NEXUS_AGENT_TOKEN:-}"
  if [ -n "$TOKEN" ]; then
    case "$TOKEN" in
      *[!0-9a-fA-F]*) echo "NEXUS_AGENT_TOKEN must be hexadecimal" >&2; exit 1 ;;
    esac
    [ "${#TOKEN}" -ge 32 ] || { echo "NEXUS_AGENT_TOKEN must be at least 32 characters" >&2; exit 1; }
  else
    TOKEN="$(/usr/local/bin/nexus gen-token)"
  fi
  PANEL_BLOCK="enabled = false"
  if [ "$MODE" = hub ]; then
    # No password_hash: the hub starts in first-run setup and the password is set in the browser.
    PANEL_BLOCK="enabled = true"
  fi
  umask 077
  cat > "$CONF" <<CONF
listen = "0.0.0.0:8790"
data_dir = "/var/lib/nexus"
agent_token = "$TOKEN"

[panel]
$PANEL_BLOCK
dir = "/usr/share/nexus/panel"

[features]
docker = true
container_exec = true
host_shell = false
power = false
CONF
  chmod 600 "$CONF"
  echo "Wrote $CONF"
fi

install -m 0644 "$ROOT/deploy/nexus.service" /etc/systemd/system/nexus.service
# A setup code from an earlier start is replaced on restart; don't print a stale one.
rm -f /var/lib/nexus/setup-code
systemctl daemon-reload
systemctl enable --now nexus
systemctl restart nexus

IP="$(hostname -I 2>/dev/null | awk '{print $1}')"
echo
echo "Nexus is running on http://${IP:-this-machine}:8790"
if [ "$MODE" = agent ]; then
  if [ -n "${NEXUS_AGENT_TOKEN:-}" ]; then
    echo "Go back to the panel and press Connect."
  else
    echo "Add it in your hub's panel under Machines with this address and token:"
    grep '^agent_token' "$CONF" | cut -d'"' -f2
  fi
else
  CODE_FILE=/var/lib/nexus/setup-code
  i=0
  while [ ! -f "$CODE_FILE" ] && [ "$i" -lt 20 ]; do sleep 0.5; i=$((i + 1)); done
  if [ -f "$CODE_FILE" ]; then
    echo "Open the address above in your browser and enter this setup code:"
    echo
    echo "    $(cat "$CODE_FILE")"
    echo
    echo "It works once. Show it again with: sudo cat $CODE_FILE"
  else
    echo "Open the address above in your browser and sign in."
  fi
fi
