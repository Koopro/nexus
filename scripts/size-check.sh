#!/bin/sh
# Measures what Nexus costs to download and run, and fails when a budget in
# scripts/size-budget.env is exceeded. Run after `cargo build --release` and `pnpm build`:
#
#   scripts/size-check.sh                 # binary + panel
#   scripts/size-check.sh --rss           # also start a throwaway hub and measure idle memory
#
# Raising a budget is allowed, but it is a decision: say why in the commit.
set -eu
cd "$(dirname "$0")/.."
. scripts/size-budget.env

BIN=${NEXUS_BIN:-agent/target/release/nexus}
PANEL=${NEXUS_PANEL:-panel/.output/public}
RSS=0
[ "${1:-}" = --rss ] && RSS=1

kb() { echo $(( ($1 + 1023) / 1024 )); }
size() { wc -c < "$1" | tr -d ' '; }
fail=0
report=""
row() { # name value_kb budget_kb
  status=ok
  if [ "$2" -gt "$3" ]; then status="OVER BUDGET"; fail=1; fi
  report="$report| $1 | $2 KB | $3 KB | $status |
"
}

[ -f "$BIN" ] || { echo "no binary at $BIN (cargo build --release first)" >&2; exit 2; }
[ -d "$PANEL" ] || { echo "no panel build at $PANEL (pnpm build first)" >&2; exit 2; }

bin=$(size "$BIN")
bin_gz=$(gzip -9c "$BIN" | wc -c | tr -d ' ')
row "Binary" "$(kb "$bin")" "$MAX_BINARY_KB"
row "Binary, gzipped (download)" "$(kb "$bin_gz")" "$MAX_BINARY_GZ_KB"

# First page load: index.html plus the scripts, styles and preloaded fonts it references, as
# brotli (what the hub serves). Lazy pages are not counted here but in the panel total.
first=$(size "$PANEL/index.html.br" 2>/dev/null || size "$PANEL/index.html")
for f in $(grep -o '/_nuxt/[^"]*\.\(js\|css\|woff2\)' "$PANEL/index.html" | sort -u); do
  p="$PANEL$f"
  if [ -f "$p.br" ]; then first=$((first + $(size "$p.br"))); else first=$((first + $(size "$p"))); fi
done
row "Panel first load (brotli)" "$(kb "$first")" "$MAX_PANEL_FIRST_LOAD_KB"

total=0
for p in $(find "$PANEL" -type f ! -name '*.br' ! -name '*.gz'); do
  if [ -f "$p.br" ]; then total=$((total + $(size "$p.br"))); else total=$((total + $(size "$p"))); fi
done
row "Panel, all pages (brotli)" "$(kb "$total")" "$MAX_PANEL_TOTAL_KB"

if [ "$RSS" = 1 ]; then
  tmp=$(mktemp -d)
  trap 'kill "$pid" 2>/dev/null || true; rm -rf "$tmp"' EXIT
  port=$(( 20000 + $$ % 20000 ))
  "$BIN" init hub -c "$tmp/nexus.toml" --data-dir "$tmp/data" >/dev/null 2>&1
  sed -i.bak "s#^listen = .*#listen = \"127.0.0.1:$port\"#; s#^enabled = true#enabled = true\ndir = \"$(pwd)/$PANEL\"#" "$tmp/nexus.toml"
  # Same as the systemd unit and the Docker image set for the static (mimalloc) builds.
  MIMALLOC_ARENA_EAGER_COMMIT=0 "$BIN" serve -c "$tmp/nexus.toml" >"$tmp/log" 2>&1 &
  pid=$!
  sleep 3
  # Load the panel once, like a browser, then let it settle.
  curl -fsS -H 'Accept-Encoding: br' "http://127.0.0.1:$port/" -o /dev/null || true
  sleep "${NEXUS_RSS_WAIT:-10}"
  rss=$(awk '/VmRSS/ {print $2}' "/proc/$pid/status")
  row "Hub idle memory (RSS)" "$rss" "$MAX_IDLE_RSS_KB"
fi

out="| What | Now | Budget | |
|---|---|---|---|
$report"
printf '%s' "$out"
[ -n "${GITHUB_STEP_SUMMARY:-}" ] && printf '## Nexus size\n\n%s' "$out" >> "$GITHUB_STEP_SUMMARY"
if [ "$fail" = 1 ]; then
  echo "Nexus got bigger than its budget. Make it smaller, or raise the budget in scripts/size-budget.env and say why." >&2
  exit 1
fi
