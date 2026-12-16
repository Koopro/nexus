#!/usr/bin/env sh
# Installs Nexus on this Linux machine as a systemd service.
#
#   sudo ./scripts/install.sh agent   # a node the hub controls (Raspberry Pi, NAS)
#   sudo ./scripts/install.sh hub     # the machine that also serves the web panel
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
  TOKEN="$(/usr/local/bin/nexus gen-token)"
  PANEL_BLOCK="enabled = false"
  if [ "$MODE" = hub ]; then
    printf 'Choose a panel password: '
    stty -echo 2>/dev/null || true
    read -r PW
    stty echo 2>/dev/null || true
    echo
    HASH="$(printf '%s\n' "$PW" | /usr/local/bin/nexus hash-password 2>/dev/null)"
    PANEL_BLOCK="enabled = true
password_hash = \"$HASH\""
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
systemctl daemon-reload
systemctl enable --now nexus
systemctl restart nexus

IP="$(hostname -I 2>/dev/null | awk '{print $1}')"
echo
echo "Nexus is running on http://${IP:-this-machine}:8790"
if [ "$MODE" = agent ]; then
  echo "Add it in your hub's panel under Nodes with this address and token:"
  grep '^agent_token' "$CONF" | cut -d'"' -f2
else
  echo "Open the address above in your browser and sign in."
fi
