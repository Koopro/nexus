#!/bin/sh
# Keeps version, changelog and README in step with the code. Run by CI; locally:
#
#   scripts/check-release.sh [BASE]     # BASE defaults to origin/main or HEAD~1
#
# Always: the version is the same in agent/Cargo.toml, agent/Cargo.lock and panel/package.json,
# and CHANGELOG.md has a section for it.
# When BASE..HEAD has a feature commit (subject starts with "feat") that changes code: the
# version went up, and CHANGELOG.md and README.md were updated in the same range.
set -eu
cd "$(dirname "$0")/.."
fail=0
err() { echo "error: $*" >&2; fail=1; }

v=$(sed -n 's/^version = "\(.*\)"/\1/p' agent/Cargo.toml | head -1)
pv=$(sed -n 's/^  "version": "\(.*\)",/\1/p' panel/package.json)
lv=$(awk 'prev ~ /^name = "nexus"$/ && /^version = / { gsub(/"/, "", $3); print $3 } { prev=$0 }' agent/Cargo.lock)
[ "$pv" = "$v" ] || err "panel/package.json has $pv, agent/Cargo.toml has $v (scripts/bump-version.sh sets both)"
[ "$lv" = "$v" ] || err "agent/Cargo.lock has $lv, agent/Cargo.toml has $v"
grep -q "^## $v\( \|$\)" CHANGELOG.md || err "CHANGELOG.md has no '## $v' section"

base=${1:-}
if [ -z "$base" ]; then
  base=$(git rev-parse -q --verify origin/main 2>/dev/null || git rev-parse -q --verify HEAD~1 2>/dev/null || true)
fi
if [ -n "$base" ] && [ "$base" != 0000000000000000000000000000000000000000 ] && git cat-file -e "$base" 2>/dev/null; then
  changed=$(git diff --name-only "$base" HEAD)
  feats=$(git log --format=%s "$base..HEAD" | grep -E '^feat(\(|:|!)' || true)
  code=$(echo "$changed" | grep -E '^(agent/src|panel/app)/' || true)
  if [ -n "$feats" ] && [ -n "$code" ]; then
    old=$(git show "$base:agent/Cargo.toml" 2>/dev/null | sed -n 's/^version = "\(.*\)"/\1/p' | head -1)
    [ "$old" != "$v" ] || err "new feature but the version is still $v (run scripts/bump-version.sh)"
    echo "$changed" | grep -qx CHANGELOG.md || err "new feature but CHANGELOG.md was not updated"
    echo "$changed" | grep -qx README.md || err "new feature but README.md was not updated"
  fi
fi
[ "$fail" = 0 ] && echo "release check ok ($v)"
exit "$fail"
