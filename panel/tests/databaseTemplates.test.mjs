import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { chmodSync, mkdtempSync, mkdirSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { test } from 'node:test'
import { databaseCompose } from '../app/utils/databaseTemplates.ts'

for (const [engine, directory, data, command] of [
  ['postgresql', '/var/lib/postgresql/data', 'pgdata', 'postgres'],
  ['mongodb', '/data/db', 'mongodb', 'mongod --auth --bind_ip_all'],
]) {
  const compose = databaseCompose(engine)

  test(`${engine} uses a pinned image and a closed network`, () => {
    assert.match(compose, /image: (postgres|mongo):[\w.-]+@sha256:[0-9a-f]{64}/)
    assert.match(compose, /networks:\n  private:\n    internal: true/)
    assert.match(compose, /security_opt: \[no-new-privileges:true\]/)
    assert.match(compose, /_PASSWORD_FILE: \/.*\.nexus-admin-password/)
    assert.doesNotMatch(compose, /(?:ports|network_mode|privileged|cap_add|env_file):|docker\.sock|_PASSWORD:/)
    assert.ok(compose.includes(`- data:${directory}`))
    if (engine === 'mongodb') assert.match(compose, /"--host","db"/)
  })

  test(`${engine} generates one credential, reuses it and fails on missing credential for existing data`, () => {
    const dir = mkdtempSync(join(tmpdir(), 'nexus-db-test-'))
    try {
      const tools = join(dir, 'bin')
      mkdirSync(tools)
      for (const [name, content] of [
        ['chown', '#!/bin/sh\nexit 0\n'], // Ownership changes need root; only the real image performs them.
        ['entrypoint', '#!/bin/sh\nprintf "%s\\n" "$*"\n'],
      ]) {
        const path = join(tools, name)
        writeFileSync(path, content)
        chmodSync(path, 0o700)
      }
      const pass = join(dir, '.nexus-admin-password')
      const bootstrap = compose.split('      - |\n')[1].split('    healthcheck:\n')[0]
        .split('\n').map(line => line.slice(8)).join('\n')
        .replaceAll('$$', () => '$') // Exactly the Compose escape in the literal block.
        .replaceAll(directory, dir)
        .replace('/usr/local/bin/docker-entrypoint.sh', join(tools, 'entrypoint'))
      const run = () => spawnSync('bash', ['-euc', bootstrap], {
        encoding: 'utf8',
        env: { ...process.env, PATH: `${tools}:${process.env.PATH}` },
      })

      const first = run()
      assert.equal(first.status, 0, first.stderr)
      assert.ok(first.stdout.startsWith(command))
      const credential = readFileSync(pass, 'utf8')
      assert.match(credential, /^[0-9a-f]{64}$/)
      assert.equal(statSync(pass).mode & 0o777, 0o400)
      assert.ok(!first.stdout.includes(credential) && !first.stderr.includes(credential))
      const marker = join(dir, data, 'data-exists')
      writeFileSync(marker, '')
      assert.equal(run().status, 0)
      assert.equal(readFileSync(pass, 'utf8'), credential)
      rmSync(pass)
      const broken = run()
      assert.notEqual(broken.status, 0)
      assert.equal(broken.stdout, '')
      assert.match(broken.stderr, /missing for existing database data/)
      assert.throws(() => statSync(pass))
    } finally {
      rmSync(dir, { recursive: true, force: true })
    }
  })
}
