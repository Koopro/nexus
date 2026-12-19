#!/usr/bin/env bash
# Run only against an explicitly disposable Docker daemon, e.g. the CI job in this repo.
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ ${NEXUS_DISPOSABLE_DOCKER:-} != 1 ]]; then
  echo 'Set NEXUS_DISPOSABLE_DOCKER=1 only on disposable Docker.' >&2
  exit 2
fi
docker info >/dev/null
test -x agent/target/debug/nexus
tmp=$(mktemp -d)
project="nexuscompose$(printf '%s' "${tmp##*.}" | tr '[:upper:]' '[:lower:]')"
port=$((21000 + $$ % 10000))
pid=
cleanup() {
  test -z "$pid" || kill "$pid" 2>/dev/null || true
  if [[ -f "$tmp/data/stacks/$project/compose.yaml" ]]; then
    docker compose -p "$project" -f "$tmp/data/stacks/$project/compose.yaml" down --volumes --remove-orphans >/dev/null 2>&1 || true
  fi
  rm -r -- "$tmp"
}
trap cleanup EXIT
mkdir -p "$tmp/data"
cat > "$tmp/nexus.toml" <<CONF
listen = "127.0.0.1:$port"
data_dir = "$tmp/data"
agent_token = "synthetic-only-compose-smoke-fixture"
[panel]
enabled = true
[discovery]
enabled = false
[update]
check = false
allow_remote = false
CONF
agent/target/debug/nexus --config "$tmp/nexus.toml" serve >"$tmp/hub.log" 2>&1 &
pid=$!
node --input-type=module - "$tmp" "$project" "$port" <<'JS'
import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import { execFileSync } from 'node:child_process'
import { setTimeout as sleep } from 'node:timers/promises'
import { buildVisual, newVisualService, readVisual } from './panel/app/utils/composeVisual.ts'

const [tmp, project, port] = process.argv.slice(2)
const url = `http://127.0.0.1:${port}`
const stacks = '/api/nodes/local/stacks'
const docker = (...args) => execFileSync('docker', args, { encoding: 'utf8' }).trim()

for (let i = 0; i < 80; i++) {
  if (await fetch(url + '/api/setup').then(r => r.ok).catch(() => false)) break
  await sleep(250)
}
const code = (await readFile(tmp + '/data/setup-code', 'utf8')).trim()
const login = await fetch(url + '/api/setup/password', {
  method: 'POST', headers: { Origin: url, 'Content-Type': 'application/json' },
  body: JSON.stringify({ code, username: 'admin', password: 'Disposable Compose fixture 33!' }),
})
assert.equal(login.status, 200)
const Cookie = login.headers.get('set-cookie').split(';', 1)[0]

async function request(path, method = 'GET', body) {
  const res = await fetch(url + path, {
    method, headers: { Origin: url, Cookie, 'Content-Type': 'application/json' },
    ...(body ? { body: JSON.stringify(body) } : {}),
  })
  const data = await res.json()
  assert.equal(res.status, 200, JSON.stringify(data))
  return data
}
async function waitJob(id) {
  assert.ok(id)
  for (let i = 0; i < 450; i++) {
    const job = await request('/api/nodes/local/jobs/' + id)
    if (job.state === 'ok' || job.state === 'failed') {
      assert.equal(job.state, 'ok', JSON.stringify(job))
      return
    }
    await sleep(250)
  }
  throw Error('Job timed out')
}

const services = ['web', 'helper'].map(name => ({
  ...newVisualService(name), image: 'nginx:stable-alpine', networks: 'test',
}))
services[0].env = 'NEXUS_SMOKE_VALUE=cash$literal'
services[0].mounts = [{ name: 'data', target: '/nexus-test-data', readonly: false }]
const built = buildVisual(services)
assert.ok(readVisual(built.text, ''))
const created = await request(stacks, 'POST', { name: project, compose: built.text, env: '', deploy: false })
assert.equal(created.job, null)
const path = stacks + '/' + project
const draft = await request(path)
assert.equal(draft.containers.length, 0)
assert.equal(draft.compose, built.text)
assert.equal(docker('volume', 'ls', '-q', '--filter', `label=com.docker.compose.project=${project}`), '')

await waitJob((await request(path + '/deploy', 'POST', {})).job)
const running = await request(path)
assert.equal(running.containers.filter(c => c.state === 'running').length, 2)
const web = running.containers.find(c => c.service === 'web')
assert.ok(web)
assert.equal(docker('inspect', '-f', '{{.HostConfig.Privileged}}', web.id), 'false')
assert.equal(docker('inspect', '-f', '{{len .HostConfig.PortBindings}}', web.id), '0')
assert.equal(docker('exec', web.id, 'printenv', 'NEXUS_SMOKE_VALUE'), 'cash$literal')
docker('exec', web.id, 'sh', '-ec', 'printf "%s" "synthetic stack data" >/nexus-test-data/check')

await waitJob((await request(path + '/stop', 'POST', {})).job)
assert.equal((await request(path)).containers.filter(c => c.state === 'running').length, 0)
assert.ok(docker('volume', 'ls', '-q', '--filter', `label=com.docker.compose.project=${project}`))
await waitJob((await request(path + '/start', 'POST', {})).job)
assert.equal(docker('exec', web.id, 'cat', '/nexus-test-data/check'), 'synthetic stack data')
console.log('PASS: save without Docker resources, deploy two services, safe defaults, literal env and volume retained after stop/start.')
JS
