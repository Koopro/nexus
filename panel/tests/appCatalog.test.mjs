import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'
import { APP_CATALOG, appStack, installProblem, newAppPassword, toYaml, validAppPassword, validAppUser, validFolder } from '../app/utils/appCatalog.ts'

const values = { port: 9000, folder: '/srv/my films', user: 'chris', timezone: 'Europe/Berlin', german: true, hosts: ['192.168.1.10', 'nexus.local'] }

for (const app of APP_CATALOG) {
  test(`${app.id}: safe stack with texts in every language`, () => {
    const { compose, env } = appStack(app, values, 'secret-password')
    assert.match(app.id, /^[a-z0-9][a-z0-9_-]+$/)
    assert.doesNotMatch(compose, /privileged|docker\.sock|cap_add|undefined|secret-password/)
    assert.equal(compose.includes('9000:'), !app.fixedPort)
    assert.equal(compose.includes('/srv/my films:'), app.fields.includes('folder'))
    // Every variable the file uses is in .env, and nothing else is.
    const used = [...new Set([...compose.matchAll(/\$\{(\w+)\}/g)].map((m) => m[1]))].sort()
    assert.deepEqual([...env.matchAll(/^(\w+)=/gm)].map((m) => m[1]).sort(), used)
    for (const lang of ['en', 'de']) {
      const t = JSON.parse(readFileSync(new URL(`../i18n/locales/${lang}/apps.json`, import.meta.url), 'utf8')).apps.catalog[app.id]
      assert.ok(t.text && t.next, `${lang} text`)
      assert.equal(!!t.folder, app.fields.includes('folder'), `${lang} folder label`)
    }
  })
}

test('writes yaml with quoted text', () => {
  assert.equal(toYaml({ a: { b: ['x: y'], c: {}, d: 'z' } }), 'a:\n  b:\n    - "x: y"\n  c: {}\n  d: "z"\n')
})

test('refuses input that means something to compose', () => {
  assert.ok(validFolder('/mnt/Meine Filme'))
  for (const p of ['mnt', '/', '/a:b', '/a$b', '/a/../etc', '/a"b', '/a\nb']) assert.ok(!validFolder(p), p)
  assert.ok(validAppUser('chris') && !validAppUser('a b') && !validAppUser(''))
  assert.ok(validAppPassword(newAppPassword()) && !validAppPassword("abcdefghij'") && !validAppPassword('short'))
  assert.match(newAppPassword(), /^([a-z2-9]{4}-){3}[a-z2-9]{4}$/)
})

test('explains common install errors', () => {
  assert.equal(installProblem('write /x: no space left on device'), 'space')
  assert.equal(installProblem('toomanyrequests: You have reached'), 'limit')
  assert.equal(installProblem('Bind for 0.0.0.0:80 failed: port is already allocated'), 'port')
  assert.equal(installProblem('dial tcp: lookup registry-1.docker.io: no such host'), 'offline')
  assert.equal(installProblem('??'), 'other')
})
