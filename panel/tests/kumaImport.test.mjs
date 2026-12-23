import { test } from 'node:test'
import assert from 'node:assert/strict'
import { checkKey, readKuma } from '../app/utils/kumaImport.ts'

const base = { active: true, interval: 60, timeout: 48, maxretries: 2, upsideDown: false, authMethod: null }
const backup = (...monitorList) => JSON.stringify({ version: '1.23.16', notificationList: [{ name: 'x', config: '{"token":"secret"}' }], monitorList })

test('a version 1 backup becomes monitors', () => {
  const rows = readKuma(backup(
    { ...base, name: 'Web', type: 'http', url: 'https://a.lan/x?y=1', method: 'GET', accepted_statuscodes: ['200-299', '401', 'evil'], ignoreTls: true, expiryNotification: true },
    { ...base, name: 'Word', type: 'keyword', url: 'http://b.lan', keyword: 'ok', invertKeyword: true, active: 0 },
    { ...base, name: 'Port', type: 'port', hostname: 'nas', port: 445, interval: 5 },
    { ...base, name: 'Ping', type: 'ping', hostname: '10.0.0.1' },
    { ...base, name: 'Name', type: 'dns', hostname: 'a.example', dns_resolve_type: 'AAAA', dns_resolve_server: '1.1.1.1,8.8.8.8' },
    { ...base, name: 'Box', type: 'docker', docker_container: '/jellyfin' },
    { ...base, name: 'Folder', type: 'group' },
  ))
  assert.deepEqual(rows.map(r => r.monitor.type), ['http', 'http', 'tcp', 'ping', 'dns', 'docker'])
  assert.deepEqual(rows[0].monitor, { name: 'Web', interval: 60, timeout: 48, retries: 2, paused: false, type: 'http', url: 'https://a.lan/x?y=1', method: 'GET', keyword: '', invert_keyword: false, accepted_status: '200-299,401', ignore_tls: true, cert_expiry_days: 14 })
  assert.equal(rows[1].monitor.paused, true)
  assert.equal(rows[1].monitor.invert_keyword, true)
  assert.equal(rows[2].monitor.interval, 20)
  assert.equal(rows[4].monitor.server, '1.1.1.1')
  assert.equal(rows[5].monitor.container, 'jellyfin')
})

test('what would check something else is left out with a reason, and no secret is carried over', () => {
  const rows = readKuma(backup(
    { ...base, name: 'a', type: 'push', pushToken: 'secret' },
    { ...base, name: 'b', type: 'http', url: 'https://a.lan', upsideDown: true },
    { ...base, name: 'c', type: 'http', url: 'https://a.lan', authMethod: 'basic', basic_auth_user: 'me', basic_auth_pass: 'secret' },
    { ...base, name: 'd', type: 'http', url: 'https://me:secret@a.lan' },
    { ...base, name: 'e', type: 'mqtt', hostname: 'broker' },
    { ...base, name: 'f', type: 'ping', hostname: '-f evil' },
  ))
  assert.deepEqual(rows.map(r => r.skip), ['cron', 'upside', 'login', 'target', 'type', 'target'])
  assert.ok(rows.every(r => r.monitor === null))
  assert.ok(!JSON.stringify(rows.filter(r => r.name !== 'd')).includes('secret'))
})

test('the metrics page of version 2', () => {
  const rows = readKuma([
    '# HELP monitor_status Monitor Status (1 = UP, 0= DOWN)',
    'monitor_cert_days_remaining{monitor_name="Web"} 60',
    'monitor_status{monitor_id="1",monitor_name="My \\"best\\" site",monitor_type="http",monitor_url="https://a.lan",monitor_hostname="null",monitor_port="null"} 1',
    'monitor_status{monitor_name="SSH",monitor_type="port",monitor_url="https://",monitor_hostname="nas",monitor_port="22"} 0',
    'monitor_status{monitor_name="Word",monitor_type="keyword",monitor_url="https://a.lan",monitor_hostname="null",monitor_port="null"} 1',
  ].join('\n'))
  assert.equal(rows[0].name, 'My "best" site')
  assert.equal(rows[0].monitor.url, 'https://a.lan')
  assert.deepEqual([rows[1].monitor.host, rows[1].monitor.port], ['nas', 22])
  assert.equal(rows[2].skip, 'target')
})

test('other files are refused', () => {
  for (const s of ['', 'hello', '{}', '[1]', '{"monitorList": 3}', '{broken']) assert.equal(readKuma(s), null)
})

test('the same check is recognised whatever its name', () => {
  const [row] = readKuma(backup({ ...base, name: 'x', type: 'port', hostname: 'nas', port: 22 }))
  assert.equal(checkKey(row.monitor), checkKey({ type: 'tcp', name: 'other', host: 'nas', port: 22 }))
  assert.notEqual(checkKey(row.monitor), checkKey({ type: 'tcp', host: 'nas', port: 23 }))
})
