#!/bin/sh
# Packs a release archive: dist/nexus-linux-ARCH.tar.gz with the binary, the panel, the
# systemd unit and the installer. Used by the release workflow; also handy for giving your
# hub a build for another CPU type (it hands out everything in dist/):
#
#   cargo zigbuild --release --target aarch64-unknown-linux-musl   # in agent/
#   ./scripts/package.sh agent/target/aarch64-unknown-linux-musl/release/nexus arm64
#
# Expects the panel build in panel/.output/public.
set -eu

[ $# -ge 2 ] || { echo "usage: $0 BINARY ARCH [OUT_DIR]" >&2; exit 2; }
BINARY="$1" ARCH="$2"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="${3:-$ROOT/dist}"
PANEL="$ROOT/panel/.output/public"

[ -f "$BINARY" ] || { echo "missing $BINARY" >&2; exit 1; }
[ -f "$PANEL/index.html" ] || { echo "missing $PANEL; build it: cd panel && pnpm build" >&2; exit 1; }

STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
mkdir -p "$STAGE/nexus" "$OUT"
install -m 0755 "$BINARY" "$STAGE/nexus/nexus"
install -m 0755 "$ROOT/scripts/install.sh" "$STAGE/nexus/install.sh"
install -m 0644 "$ROOT/deploy/nexus.service" "$STAGE/nexus/nexus.service"
cp -r "$PANEL" "$STAGE/nexus/panel"
OUT="$(cd "$OUT" && pwd)"
tar -czf "$OUT/nexus-linux-$ARCH.tar.gz" --owner=0 --group=0 -C "$STAGE" nexus
echo "$OUT/nexus-linux-$ARCH.tar.gz"
