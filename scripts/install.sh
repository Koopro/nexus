#!/bin/sh
# Installs, updates and removes Nexus on a Linux machine with systemd.
#
# From your hub, for a machine you add (the panel's "Add a machine" shows this with a token):
#   curl -fsSL http://HUB:8790/install.sh | sudo NEXUS_FROM=http://HUB:8790 NEXUS_AGENT_TOKEN=... sh -s agent
#
# From a release (once the release files can be downloaded, see README.md):
#   curl -fsSL https://github.com/Koopro/nexus/releases/latest/download/install.sh | sudo sh -s hub
#
# From a source checkout, after building (cargo build --release, pnpm build):
#   sudo ./scripts/install.sh hub
#
# Once installed, the same script is `nexusctl`:
#   sudo nexusctl update | uninstall [--purge] | status | setup-code | logs | version
#
# Optional settings:
#   NEXUS_AGENT_TOKEN   token for a new agent; one is made if not given
#   NEXUS_FROM          a hub's address; download from that hub instead of the release URL
#   NEXUS_RELEASE_URL   where release files live (default: GitHub releases of Koopro/nexus)
#   NEXUS_DOCKER        yes: also install Docker if it is missing; no: don't ask
#   NEXUS_TAILSCALE     yes: make this machine private: set up Tailscale and let only your own
#                       devices reach Nexus; no: don't ask on a machine with a public address
#   NEXUS_TARBALL       install this nexus-linux-ARCH.tar.gz file
set -eu
umask 022

RELEASE_URL="${NEXUS_RELEASE_URL:-https://github.com/Koopro/nexus/releases/latest/download}"
BIN=/usr/local/bin/nexus
CTL=/usr/local/bin/nexusctl
SHARE=/usr/share/nexus
CONF_DIR=/etc/nexus
CONF=$CONF_DIR/nexus.toml
STATE=$CONF_DIR/install.env
DATA=/var/lib/nexus
UNIT=/etc/systemd/system/nexus.service
PORT=8790

say() { printf '%s\n' "$*"; }
step() { printf '==> %s\n' "$*"; }
warn() { printf 'warning: %s\n' "$*" >&2; }
die() { printf 'error: %s\n' "$*" >&2; exit 1; }

usage() {
  cat <<'EOF'
Nexus installer

  install.sh hub              install a hub: this machine also serves the web panel
  install.sh agent            install an agent: a machine a hub controls (Pi, NAS)
  nexusctl update             update from where Nexus was installed (hub or release)
  nexusctl uninstall          remove Nexus, keep settings and data
  nexusctl uninstall --purge  remove Nexus with its settings and data
  nexusctl status             service state, version, address
  nexusctl private            reach Nexus only through Tailscale (for rented servers)
  nexusctl setup-code         show the hub's one-time setup code
  nexusctl logs               follow the service log
  nexusctl version            installed version
EOF
}

# ------------------------------------------------------------------------------------------
# Checks

need_root() { [ "$(id -u)" -eq 0 ] || die "run as root: sudo nexusctl $1 (or sudo sh install.sh $1)"; }

check_system() {
  [ "$(uname -s)" = Linux ] || die "Nexus runs on Linux. Elsewhere, use Docker (compose.yaml)."
  [ -d /run/systemd/system ] || die "this machine does not run systemd. Use Docker instead (compose.yaml)."
  command -v tar >/dev/null || die "tar is missing"
}

detect_arch() {
  case "$(uname -m)" in
    x86_64 | amd64) ARCH=amd64 ;;
    aarch64 | arm64) ARCH=arm64 ;;
    armv7* | armv8l) ARCH=armv7 ;;
    *) ARCH="$(uname -m)" ;;
  esac
}

# fetch URL FILE: download, failing on HTTP errors.
fetch() {
  if command -v curl >/dev/null; then
    curl -fsSL --retry 2 -o "$2" "$1"
  elif command -v wget >/dev/null; then
    wget -q -O "$2" "$1"
  else
    die "curl or wget is needed to download Nexus"
  fi
}

# check_sum DIR FILE: verify DIR/FILE against DIR/SHA256SUMS.
check_sum() {
  [ -s "$1/SHA256SUMS" ] || { warn "no checksums to verify $2 against"; return 0; }
  command -v sha256sum >/dev/null || { warn "sha256sum is missing, cannot verify $2"; return 0; }
  line="$(grep " [* ]$2\$" "$1/SHA256SUMS" || true)"
  [ -n "$line" ] || die "$2 is not listed in SHA256SUMS"
  (cd "$1" && printf '%s\n' "$line" | sha256sum -c --status) || die "$2 does not match its checksum; try again"
}

port_check() {
  command -v ss >/dev/null || return 0
  systemctl is-active --quiet nexus 2>/dev/null && return 0
  if ss -ltnH "sport = :$PORT" 2>/dev/null | grep -q .; then
    warn "port $PORT is already used by another program; Nexus cannot start until it is free"
  fi
  return 0
}

runs() { "$1" --version >/dev/null 2>&1; }

# ------------------------------------------------------------------------------------------
# Getting a bundle: a directory with the nexus binary, nexus.service, install.sh and, for a
# hub, panel/. Sets BUNDLE, SOURCE (where updates come from) and ARCHIVE (the .tar.gz, if any).

SCRIPT_DIR=""
case "$0" in
  */*) SCRIPT_DIR="$(cd "$(dirname "$0")" 2>/dev/null && pwd || true)" ;;
esac

unpack() {
  rm -rf "$WORK/bundle"
  mkdir -p "$WORK/bundle"
  tar -xzf "$1" -C "$WORK/bundle" || die "could not unpack $1"
  BUNDLE="$WORK/bundle/nexus"
  [ -f "$BUNDLE/nexus" ] || die "$1 does not contain a Nexus build"
  ARCHIVE="$1"
}

# A source checkout: scripts/install.sh with agent/ and panel/ next to it.
from_checkout() {
  ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
  b="$ROOT/agent/target/release/nexus"
  [ -x "$b" ] || die "missing $b; build it first: cd agent && cargo build --release"
  BUNDLE="$WORK/bundle/nexus"
  mkdir -p "$BUNDLE"
  cp "$b" "$BUNDLE/nexus"
  cp "$ROOT/deploy/nexus.service" "$ROOT/scripts/install.sh" "$BUNDLE/"
  if [ -f "$ROOT/panel/.output/public/index.html" ]; then
    cp -r "$ROOT/panel/.output/public" "$BUNDLE/panel"
  elif [ "$MODE" = hub ]; then
    die "missing panel build; build it first: cd panel && pnpm install && pnpm build"
  fi
  SOURCE="checkout:$ROOT"
}

# Download from a hub or a release. Without a build for this CPU type, or one that does not
# run here, build from the source archive instead.
from_url() { # from_url BASE_URL KIND
  base="${1%/}"
  file="nexus-linux-$ARCH.tar.gz"
  step "Downloading Nexus for $ARCH from $base"
  fetch "$base/SHA256SUMS" "$WORK/SHA256SUMS" 2>/dev/null || : > "$WORK/SHA256SUMS"
  if fetch "$base/$file" "$WORK/$file" 2>/dev/null; then
    check_sum "$WORK" "$file"
    unpack "$WORK/$file"
  fi
  if [ -z "${BUNDLE:-}" ] || ! runs "$BUNDLE/nexus"; then
    fetch "$base/nexus-src.tar.gz" "$WORK/nexus-src.tar.gz" 2>/dev/null ||
      die "no Nexus build for $ARCH at $base, and no source to build one from"
    check_sum "$WORK" nexus-src.tar.gz
    build_from_source "$WORK/nexus-src.tar.gz"
  fi
  SOURCE="$2:$base"
}

# Builds Nexus on this machine. Takes a while (10-30 minutes on a Raspberry Pi).
build_from_source() {
  [ "$MODE" = agent ] || die "no ready build for $ARCH; install the hub from a release or a checkout"
  step "No ready build for $ARCH; building Nexus here from source (10-30 minutes on a Pi)"
  rm -rf "$WORK/src"
  mkdir -p "$WORK/src"
  tar -xzf "$1" -C "$WORK/src"
  [ -d "$WORK/src/agent" ] || die "the source archive has no agent/"
  if ! command -v cc >/dev/null; then
    command -v apt-get >/dev/null || die "a C compiler is needed to build Nexus; install gcc and try again"
    step "Installing a C compiler (build-essential)"
    apt-get update -qq && apt-get install -y -qq build-essential >/dev/null
  fi
  if ! command -v cargo >/dev/null; then
    # Rust goes to /var/cache/nexus/rust so nobody's home folder is touched.
    export RUSTUP_HOME=/var/cache/nexus/rust/rustup CARGO_HOME=/var/cache/nexus/rust/cargo
    if [ ! -x "$CARGO_HOME/bin/cargo" ]; then
      step "Installing Rust to /var/cache/nexus/rust"
      fetch https://sh.rustup.rs "$WORK/rustup.sh"
      sh "$WORK/rustup.sh" -y -q --no-modify-path --profile minimal >/dev/null
    fi
    PATH="$CARGO_HOME/bin:$PATH"
  fi
  (cd "$WORK/src/agent" && cargo build --release --locked) || die "the build failed"
  BUNDLE="$WORK/bundle/nexus" ARCHIVE=""
  rm -rf "$WORK/bundle"
  mkdir -p "$BUNDLE"
  cp "$WORK/src/agent/target/release/nexus" "$BUNDLE/nexus"
  cp "$WORK/src/deploy/nexus.service" "$WORK/src/scripts/install.sh" "$BUNDLE/"
}

get_bundle() {
  BUNDLE="" ARCHIVE="" SOURCE=""
  if [ -n "${NEXUS_TARBALL:-}" ]; then
    unpack "$NEXUS_TARBALL"
    SOURCE="tarball:$NEXUS_TARBALL"
  elif [ -n "${NEXUS_FROM:-}" ]; then
    from_url "${NEXUS_FROM%/}/dist" hub
  elif [ -n "$SCRIPT_DIR" ] && [ -f "$SCRIPT_DIR/nexus" ] && [ -f "$SCRIPT_DIR/nexus.service" ]; then
    # Run from an unpacked release archive.
    BUNDLE="$SCRIPT_DIR"
    SOURCE="dir:$SCRIPT_DIR"
  elif [ -n "$SCRIPT_DIR" ] && [ -d "$SCRIPT_DIR/../agent" ] && [ -d "$SCRIPT_DIR/../panel" ]; then
    from_checkout
  else
    from_url "$RELEASE_URL" release
  fi
}

# ------------------------------------------------------------------------------------------
# A hub hands out this script and its builds at /install.sh and /dist/, so adding a machine
# takes one command and no internet.

fill_dist() {
  nd="$SHARE/dist.new"
  rm -rf "$nd"
  mkdir -p "$nd"
  cp "$BUNDLE/install.sh" "$nd/install.sh"
  own="nexus-linux-$ARCH.tar.gz"
  if [ -n "$ARCHIVE" ]; then
    cp "$ARCHIVE" "$nd/$own"
  else
    # The agent needs no panel.
    tar -czf "$nd/$own" -C "$(dirname "$BUNDLE")" --exclude=nexus/panel "$(basename "$BUNDLE")"
  fi
  case "$SOURCE" in
    checkout:*)
      root="${SOURCE#checkout:}"
      # Builds for other CPU types, made with scripts/package.sh.
      for f in "$root"/dist/nexus-linux-*.tar.gz; do
        [ -f "$f" ] && [ "$(basename "$f")" != "$own" ] && cp "$f" "$nd/"
      done
      if command -v git >/dev/null && git -c safe.directory='*' -C "$root" rev-parse -q HEAD >/dev/null 2>&1; then
        git -c safe.directory='*' -C "$root" archive --format=tar.gz -o "$nd/nexus-src.tar.gz" HEAD
      fi
      ;;
    release:*)
      base="${SOURCE#release:}"
      for a in amd64 arm64 armv7; do
        f="nexus-linux-$a.tar.gz"
        [ "$f" = "$own" ] && continue
        fetch "$base/$f" "$nd/$f" 2>/dev/null || rm -f "$nd/$f"
      done
      fetch "$base/nexus-src.tar.gz" "$nd/nexus-src.tar.gz" 2>/dev/null || rm -f "$nd/nexus-src.tar.gz"
      ;;
  esac
  if command -v sha256sum >/dev/null; then
    (cd "$nd" && sha256sum nexus-*.tar.gz > SHA256SUMS)
  fi
  chmod -R a+rX "$nd"
  rm -rf "$SHARE/dist"
  mv "$nd" "$SHARE/dist"
}

# ------------------------------------------------------------------------------------------

version_of() { "$1" --version 2>/dev/null | awk '{print $2}'; }

wait_until_up() {
  i=0
  while [ "$i" -lt 30 ]; do
    if command -v curl >/dev/null; then
      code="$(curl -s -o /dev/null -w '%{http_code}' "http://127.0.0.1:$PORT/api/v1/info" || true)"
      [ -n "$code" ] && [ "$code" != 000 ] && return 0
    elif [ "$i" -ge 6 ] && systemctl is-active --quiet nexus; then
      return 0
    fi
    sleep 0.5
    i=$((i + 1))
  done
  warn "Nexus did not come up. Its log:"
  journalctl -u nexus -n 20 --no-pager >&2 || true
  exit 1
}

address() {
  ip=""
  if is_private; then ip="$(tailscale_ip)"; fi
  [ -n "$ip" ] || ip="$(hostname -I 2>/dev/null | awk '{print $1}')"
  say "http://${ip:-$(hostname)}:$PORT"
}

# Asks on the terminal, also when this script itself comes through a pipe. No terminal: no.
confirm() {
  # In a subshell: sh ends the whole script when this fails for `:`.
  (: < /dev/tty) 2>/dev/null || return 1
  printf '%s [Y/n] ' "$1" > /dev/tty
  read -r answer < /dev/tty || return 1
  case "$answer" in "" | [YyJj]*) return 0 ;; *) return 1 ;; esac
}

# ------------------------------------------------------------------------------------------
# Machines outside the home. Tailscale is a private, encrypted network between your own devices;
# with it, Nexus on a rented server is not open to the internet.

TAILNET=100.64.0.0/10

is_private() { grep -qsF "allow_from = [\"$TAILNET\"]" "$CONF"; }

tailscale_ip() { tailscale ip -4 2>/dev/null | head -n 1; }

# True when this machine itself has an address anyone on the internet can call.
has_public_address() {
  hostname -I 2>/dev/null | tr ' ' '\n' | awk -F. 'NF == 4 &&
    !($1 == 10 || $1 == 127 || ($1 == 172 && $2 >= 16 && $2 <= 31) || ($1 == 192 && $2 == 168) ||
      ($1 == 169 && $2 == 254) || ($1 == 100 && $2 >= 64 && $2 <= 127)) { found = 1 } END { exit !found }'
}

setup_tailscale() {
  if ! command -v tailscale >/dev/null; then
    step "Installing Tailscale"
    fetch "${NEXUS_TAILSCALE_URL:-https://tailscale.com/install.sh}" "$WORK/tailscale.sh" &&
      sh "$WORK/tailscale.sh" > "$WORK/tailscale.log" 2>&1 || {
      tail -n 5 "$WORK/tailscale.log" >&2 2>/dev/null || true
      return 1
    }
  fi
  [ -n "$(tailscale_ip)" ] && tailscale status >/dev/null 2>&1 && return 0
  say
  say "Now sign in to Tailscale. Open the link below on your PC or phone, and use the same"
  say "account on every device that should reach Nexus. This waits until you are done."
  tailscale up --accept-dns=false --timeout 15m ${NEXUS_TAILSCALE_ARGS:-} || return 1
  [ -n "$(tailscale_ip)" ]
}

# Sets PRIVATE=1 when only the person's own devices shall reach Nexus on this machine.
offer_private() {
  PRIVATE=""
  case "${NEXUS_TAILSCALE:-ask}" in
    yes | 1)
      setup_tailscale || die "Tailscale is not connected, so nothing was installed. Run the same command again."
      PRIVATE=1
      return 0
      ;;
    no | 0) return 0 ;;
  esac
  has_public_address || return 0
  if confirm "This machine can be reached from the whole internet, as rented servers can. Nexus should be
open to your own devices only, through Tailscale (free for personal use). Set it up now?"; then
    setup_tailscale || die "Tailscale is not connected, so nothing was installed. Run the same command again,
or with NEXUS_TAILSCALE=no to install without it."
    PRIVATE=1
  else
    warn "Nexus will be open to the internet, without encryption. Set up a firewall, or run: sudo nexusctl private"
  fi
}

# Only Tailscale addresses may connect (this machine itself always may).
make_private() {
  is_private && return 0
  # A list over several lines can't be replaced safely.
  if grep '^allow_from *=' "$CONF" | grep -vq '\]'; then die "set allow_from = [\"$TAILNET\"] in $CONF yourself"; fi
  sed -i '/^allow_from *=/d' "$CONF"
  # Top-level settings must stand before the first [section].
  sed -i "0,/^agent_token/s|^agent_token|allow_from = [\"$TAILNET\"]\n&|" "$CONF"
  is_private || die "could not change $CONF; add this line at the top: allow_from = [\"$TAILNET\"]"
}

private() {
  need_root private
  [ -f "$CONF" ] || die "Nexus is not installed"
  WORK="$(mktemp -d)"
  trap 'rm -rf "$WORK"' EXIT
  setup_tailscale || die "Tailscale is not connected; nothing was changed"
  make_private
  systemctl restart nexus
  wait_until_up
  say
  say "Only your own Tailscale devices can reach Nexus here now: $(address)"
  if grep -qs '^MODE=agent' "$STATE"; then
    say "In your hub's panel, remove this machine and connect it again with that address."
  else
    say "Install Tailscale on your PC and phone too, with the same account: https://tailscale.com/download"
  fi
}

# Apps run in Docker. Offers to install it with Docker's own script; never without a yes.
offer_docker() {
  if command -v docker >/dev/null || [ -S /var/run/docker.sock ]; then return 0; fi
  case "${NEXUS_DOCKER:-ask}" in
    yes | 1) ;;
    no | 0) return 0 ;;
    *)
      confirm "Nexus runs apps with Docker, which is not on this machine yet.
Install it now (from get.docker.com)?" || return 0
      ;;
  esac
  step "Installing Docker (this takes a minute or two)"
  if fetch "${NEXUS_DOCKER_URL:-https://get.docker.com}" "$WORK/get-docker.sh" && sh "$WORK/get-docker.sh" > "$WORK/docker.log" 2>&1; then
    systemctl enable --now docker >/dev/null 2>&1 || true
  else
    tail -n 5 "$WORK/docker.log" >&2 2>/dev/null || true
    warn "Docker could not be installed. Nexus works without it, and you can add it later: https://docs.docker.com/engine/install/"
  fi
}

# A new agent tells its hub that it is there, so nobody has to type its address in the panel.
# The token goes through stdin, not the command line.
report_to_hub() {
  [ -n "${NEXUS_FROM:-}" ] && [ -n "${NEXUS_AGENT_TOKEN:-}" ] && command -v curl >/dev/null || return 1
  printf 'Authorization: Bearer %s\n' "$NEXUS_AGENT_TOKEN" |
    curl -fsS --max-time 40 -o /dev/null -X POST -H @- "${NEXUS_FROM%/}/api/join" 2>/dev/null
}

install_nexus() {
  need_root "$MODE"
  check_system
  detect_arch
  [ -f "$CONF" ] || port_check
  WORK="$(mktemp -d)"
  trap 'rm -rf "$WORK"' EXIT

  old=""
  [ -x "$BIN" ] && old="$(version_of "$BIN" || true)"
  # First, because a hub at home can only be reached through it. Not on updates.
  PRIVATE=""
  [ -f "$CONF" ] && [ -z "${NEXUS_TAILSCALE:-}" ] || offer_private
  get_bundle

  runs "$BUNDLE/nexus" || die "this Nexus build does not run on this machine ($ARCH)"
  new="$(version_of "$BUNDLE/nexus")"

  step "Installing Nexus $new as $MODE"
  install -d -m 0755 "$CONF_DIR" "$DATA"
  # Copy, then rename, so a running service never sees a half-written binary.
  install -m 0755 "$BUNDLE/nexus" "$BIN.new"
  mv -f "$BIN.new" "$BIN"
  install -m 0755 "$BUNDLE/install.sh" "$CTL"
  install -m 0644 "$BUNDLE/nexus.service" "$UNIT"

  if [ "$MODE" = hub ]; then
    [ -f "$BUNDLE/panel/index.html" ] || die "this build has no panel, which a hub needs"
    install -d -m 0755 "$SHARE"
    rm -rf "$SHARE/panel.new"
    cp -r "$BUNDLE/panel" "$SHARE/panel.new"
    chmod -R a+rX "$SHARE/panel.new"
    rm -rf "$SHARE/panel"
    mv "$SHARE/panel.new" "$SHARE/panel"
    fill_dist
  fi

  # Before the service starts, so Nexus finds Docker right away. Not on updates.
  [ -n "$old" ] || offer_docker

  # Writes nexus.toml (mode 600) only if there is none; takes NEXUS_AGENT_TOKEN.
  "$BIN" --config "$CONF" init "$MODE"
  [ -z "$PRIVATE" ] || make_private
  printf "MODE=%s\nSOURCE='%s'\n" "$MODE" "$SOURCE" > "$STATE"
  chmod 600 "$STATE"

  # A setup code from an earlier start is replaced on restart; don't print a stale one.
  rm -f "$DATA/setup-code" "$DATA/local-name"
  systemctl daemon-reload
  systemctl enable nexus >/dev/null 2>&1
  systemctl restart nexus
  wait_until_up

  say
  [ -n "$old" ] && [ "$old" != "$new" ] && say "Updated Nexus $old -> $new."
  if ! command -v docker >/dev/null && [ ! -S /var/run/docker.sock ]; then
    say "Docker is not installed here, so container features stay off until it is."
  fi
  say "Nexus is running on $(address)"
  if [ "$MODE" = agent ]; then
    if [ -n "${NEXUS_AGENT_TOKEN:-}" ]; then
      if report_to_hub; then
        say "Done: this machine now shows up in your panel."
      else
        say "Go back to the panel, enter this machine's address and press Connect."
      fi
    elif [ -z "$old" ]; then
      say "Add it in your hub's panel under Machines with this address and token:"
      grep '^agent_token' "$CONF" | cut -d'"' -f2
    fi
  else
    show_setup_code wait
  fi
}

# The name the hub picked on the network, e.g. nexus.local. It needs a few seconds to settle.
show_local_name() {
  i=0
  is_private && return 0
  while [ ! -s "$DATA/local-name" ] && [ "$i" -lt 12 ]; do sleep 0.5; i=$((i + 1)); done
  [ -s "$DATA/local-name" ] || return 0
  say "Easy to remember for later: http://$(cat "$DATA/local-name"):$PORT"
}

show_setup_code() {
  f="$DATA/setup-code"
  if [ "${1:-}" = wait ]; then
    i=0
    while [ ! -f "$f" ] && [ "$i" -lt 20 ]; do sleep 0.5; i=$((i + 1)); done
  fi
  if [ -f "$f" ]; then
    # The code sits behind the #, which browsers never send over the network.
    say
    if is_private; then
      say "Next: install Tailscale on your PC or phone too, with the same account: https://tailscale.com/download"
      say "Then open this link there and choose a password:"
    else
      say "Next: open this link in the browser of your PC or phone (same network) and choose a password:"
    fi
    say
    say "    $(address)/setup#code=$(cat "$f")"
    say
    say "If it asks for the setup code: $(cat "$f")"
    say "It works once. Show it again with: sudo nexusctl setup-code"
    show_local_name
  elif [ "${1:-}" = wait ]; then
    show_local_name
    say "Open the address above in your browser and sign in."
  else
    say "No setup code: the panel password is already set."
  fi
}

update() {
  [ -f "$STATE" ] || die "Nexus was not installed with this script ($STATE is missing)"
  MODE="" SOURCE=""
  # shellcheck disable=SC1090
  . "$STATE"
  [ -n "$MODE" ] || die "$STATE is incomplete"
  unset NEXUS_TARBALL NEXUS_AGENT_TOKEN NEXUS_FROM NEXUS_TAILSCALE
  SCRIPT_DIR=""
  case "$SOURCE" in
    hub:*) NEXUS_FROM="${SOURCE#hub:}"; NEXUS_FROM="${NEXUS_FROM%/dist}" ;;
    release:*) RELEASE_URL="${SOURCE#release:}" ;;
    checkout:*)
      root="${SOURCE#checkout:}"
      [ -d "$root/scripts" ] || die "the checkout $root is gone; run install.sh from a new one"
      say "Installing what is built in $root. To get a newer version, first run there:"
      say "  git pull && (cd agent && cargo build --release) && (cd panel && pnpm build)"
      SCRIPT_DIR="$root/scripts"
      ;;
    *) die "installed from a file; run install.sh from the new release instead" ;;
  esac
  install_nexus
}

uninstall() {
  need_root uninstall
  step "Removing Nexus"
  systemctl disable --now nexus >/dev/null 2>&1 || true
  rm -f "$UNIT" "$BIN" "$CTL"
  rm -rf "$SHARE" /var/cache/nexus
  systemctl daemon-reload || true
  if [ "${1:-}" = --purge ]; then
    rm -rf "$CONF_DIR" "$DATA"
    say "Removed Nexus with its settings and data."
  else
    say "Removed Nexus. Settings in $CONF_DIR and data in $DATA are kept."
    say "To remove them too: sudo rm -rf $CONF_DIR $DATA"
  fi
}

status() {
  [ -x "$BIN" ] || { say "Nexus is not installed."; return 0; }
  say "Nexus   $(version_of "$BIN")"
  if [ -r "$STATE" ]; then
    MODE="" SOURCE=""
    # shellcheck disable=SC1090
    . "$STATE"
    say "Role    $MODE"
    say "From    ${SOURCE#*:}"
  fi
  say "Service $(systemctl is-active nexus 2>/dev/null || true)"
  say "Address $(address)"
  if [ -s "$DATA/local-name" ]; then say "        http://$(cat "$DATA/local-name"):$PORT"; fi
}

CMD="${1:-}"
[ $# -gt 0 ] && shift
case "$CMD" in
  hub | agent) MODE="$CMD"; install_nexus ;;
  update | upgrade) need_root update; update ;;
  uninstall | remove) uninstall "$@" ;;
  status) status ;;
  private) private ;;
  setup-code) need_root setup-code; show_setup_code ;;
  logs) exec journalctl -u nexus -f ;;
  version | --version) version_of "$BIN" ;;
  help | -h | --help) usage ;;
  *) usage >&2; exit 2 ;;
esac
