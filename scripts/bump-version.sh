#!/bin/sh
# Gives Nexus a new version everywhere it is written down, and turns the "## Unreleased" notes
# in CHANGELOG.md into that version's section. Every feature ends with this:
#
#   scripts/bump-version.sh            # 1.0.0-alpha.1 -> 1.0.0-alpha.2, 1.1.0 -> 1.2.0
#   scripts/bump-version.sh patch      # 1.1.0 -> 1.1.1 (fixes only)
#   scripts/bump-version.sh 1.1.0      # exactly this
set -eu
cd "$(dirname "$0")/.."
old=$(sed -n 's/^version = "\(.*\)"/\1/p' agent/Cargo.toml | head -1)
base=${old%%-*}
pre=$( [ "$old" != "$base" ] && echo "${old#*-}" || true )
IFS=. read -r major minor patch <<EOV
$base
EOV
case "${1:-}" in
  "")
    if [ -n "$pre" ]; then
      n=${pre##*.}; new="$base-${pre%.*}.$((n + 1))"
    else
      new="$major.$((minor + 1)).0"
    fi ;;
  patch) new="$major.$minor.$((patch + 1))" ;;
  minor) new="$major.$((minor + 1)).0" ;;
  major) new="$((major + 1)).0.0" ;;
  [0-9]*) new=$1 ;;
  *) echo "usage: $0 [patch|minor|major|X.Y.Z]" >&2; exit 2 ;;
esac

# Only the first `version =` in Cargo.toml is the package's own.
awk -v v="$new" '!done && /^version = / { print "version = \"" v "\""; done=1; next } { print }' agent/Cargo.toml > agent/Cargo.toml.tmp
mv agent/Cargo.toml.tmp agent/Cargo.toml
awk -v v="$new" 'prev ~ /^name = "nexus"$/ && /^version = / { print "version = \"" v "\""; prev=""; next } { prev=$0; print }' agent/Cargo.lock > agent/Cargo.lock.tmp
mv agent/Cargo.lock.tmp agent/Cargo.lock
sed "s/^  \"version\": \".*\",/  \"version\": \"$new\",/" panel/package.json > panel/package.json.tmp
mv panel/package.json.tmp panel/package.json

if grep -q '^## Unreleased' CHANGELOG.md; then
  awk -v h="## $new ($(date +%Y-%m-%d))" '!done && /^## Unreleased/ { print h; done=1; next } { print }' CHANGELOG.md > CHANGELOG.md.tmp
  mv CHANGELOG.md.tmp CHANGELOG.md
else
  echo "note: no '## Unreleased' section in CHANGELOG.md; add the notes for $new by hand" >&2
fi
echo "$old -> $new"
