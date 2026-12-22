#!/bin/sh
# Writes the official plugins that are not part of the binary into one file, package id -> package text. A release lists
# its checksum in the signed SHA256SUMS; the panel installs plugins from it (docs/plugins.md).
#
#   scripts/plugin-list.sh dist/plugins.json
set -eu
out=${1:?usage: plugin-list.sh OUT}
case $out in /*) ;; *) out=$PWD/$out ;; esac
cd "$(dirname "$0")/.."
jq -n --indent 0 'reduce inputs as $p ({}; .[$p.id] = ($p | tojson))' plugins/*.json > "$out"
echo "$(jq length "$out") plugins in $out"
