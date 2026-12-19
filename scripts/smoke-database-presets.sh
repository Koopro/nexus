#!/bin/bash
# Manual / CI smoke test. Use a disposable Docker host that can pull the official images.
# Every object belongs to a unique project created here; no host ports or real data.
set -euo pipefail
cd "$(dirname "$0")/.."
command -v docker >/dev/null || { echo "Docker Engine and Compose v2 are required." >&2; exit 1; }
docker compose version >/dev/null
docker info --format '{{.ServerVersion}}' >/dev/null
node --version >/dev/null

tmp=$(mktemp -d /tmp/nexusdb-smoke.XXXXXXXXXXXXXXXXXXXXXXXX)
prefix="nexusdb$(basename "$tmp" | sed 's/.*\.//' | tr '[:upper:]' '[:lower:]')"
cleanup() {
  local status=$?
  trap - EXIT
  for engine in postgresql mongodb; do
    if [ -f "$tmp/$engine.yaml" ]; then
      docker compose -p "$prefix$engine" -f "$tmp/$engine.yaml" down --volumes --remove-orphans >/dev/null || status=1
    fi
  done
  rm -r -- "$tmp"
  exit "$status"
}
trap cleanup EXIT

node --input-type=module - "$tmp" <<'JS'
import { writeFileSync } from 'node:fs'
import { databaseCompose } from './panel/app/utils/databaseTemplates.ts'
for (const engine of ['postgresql', 'mongodb']) {
  writeFileSync(`${process.argv[2]}/${engine}.yaml`, databaseCompose(engine))
}
JS

dc() { docker compose -p "$prefix$engine" -f "$tmp/$engine.yaml" "$@"; }
private_service() {
  local id
  id=$(dc ps -q db)
  test -n "$id"
  test "$(docker inspect --format '{{len .HostConfig.PortBindings}}' "$id")" = 0
  test "$(docker network inspect --format '{{.Internal}}' "${prefix}${engine}_private")" = true
}
pg() {
  dc exec -T db bash -euc '
    PGPASSWORD="$(cat "$POSTGRES_PASSWORD_FILE")"
    export PGPASSWORD
    exec psql -X -w -At -v ON_ERROR_STOP=1 -h 127.0.0.1 -U nexus_admin -d app -c "$1"
  ' -- "$1"
}
mongo() {
  dc exec -T db mongosh --norc --quiet --host 127.0.0.1 --eval "
    const admin = db.getSiblingDB('admin');
    const pw = require('node:fs').readFileSync('/data/db/.nexus-admin-password', 'utf8');
    admin.auth('nexus_admin', pw);
    const smoke = db.getSiblingDB('app').smoke;
    $1"
}

for engine in postgresql mongodb; do
  dc config --quiet
  dc up -d --wait --wait-timeout 180
  private_service
  case "$engine" in
    postgresql)
      pg 'CREATE TABLE smoke (n integer); INSERT INTO smoke VALUES (42);' >/dev/null
      test "$(pg 'SELECT n FROM smoke')" = 42
      if dc exec -T db env -u PGPASSWORD psql -X -w -h 127.0.0.1 -U nexus_admin -d app -c 'SELECT n FROM smoke' >/dev/null 2>&1; then
        echo 'PostgreSQL allowed an unauthenticated read.' >&2; exit 1
      fi
      ;;
    mongodb)
      mongo 'smoke.insertOne({n: 42}); quit(smoke.findOne().n === 42 ? 0 : 1)' >/dev/null
      dc exec -T db mongosh --norc --quiet --host 127.0.0.1 --eval "
        try { db.getSiblingDB('app').smoke.findOne(); quit(1) }
        catch (e) { quit(e.code === 13 ? 0 : 2) }" >/dev/null
      ;;
  esac
  dc down
  dc up -d --wait --wait-timeout 180
  private_service
  case "$engine" in
    postgresql) test "$(pg 'SELECT n FROM smoke')" = 42 ;;
    mongodb) mongo 'quit(smoke.findOne().n === 42 ? 0 : 1)' >/dev/null ;;
  esac
  echo "$engine: private network, authenticated operation, unauthenticated read denied, volume persisted"
done
