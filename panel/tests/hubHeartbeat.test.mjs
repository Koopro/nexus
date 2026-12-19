import assert from 'node:assert/strict'
import { test } from 'node:test'
import { otherHubMonitor } from '../app/utils/hubHeartbeat.ts'

test('builds a private pull-check with three misses and no relaxed TLS', () => {
  const result = otherHubMonitor(' https://primary.home.arpa:9443/ ', 'receiver.home.arpa')
  assert.deepEqual(result, {
    ok: true, host: 'primary.home.arpa:9443',
    check: {
      type: 'http', url: 'https://primary.home.arpa:9443/api/setup',
      method: 'GET', keyword: '"needs_password"', invert_keyword: false, accepted_status: '200',
      ignore_tls: false, cert_expiry_days: 0, interval: 60, timeout: 5, retries: 2,
    },
  })
})

test('permits a different LAN or VPN origin without adding credentials', () => {
  assert.equal(otherHubMonitor('http://192.168.10.3:8790', '192.168.10.2').check.url, 'http://192.168.10.3:8790/api/setup')
  assert.equal(otherHubMonitor('http://[fd7a:115c:a1e0::44]:8790', '[fd7a:115c:a1e0::22]').check.url, 'http://[fd7a:115c:a1e0::44]:8790/api/setup')
})

test('rejects obvious same-hub and loopback addresses, including different ports', () => {
  for (const address of [
    'http://localhost:8790', 'http://localhost.:8790', 'http://127.1:8790',
    'http://127.0.0.2', 'http://[::1]:8790', 'http://[::ffff:127.0.0.1]',
    'http://0.0.0.0', 'http://[::]', 'https://RECEIVER.home.arpa.:8443',
  ]) {
    assert.deepEqual(otherHubMonitor(address, 'receiver.home.arpa'), { ok: false, reason: 'sameHost' }, address)
  }
})

test('rejects credentials and accepts only bare HTTP or HTTPS origins', () => {
  for (const address of [
    '', 'ftp://primary.home.arpa', 'http:primary.home.arpa',
    'https://user:pass@primary.home.arpa', 'https://primary.home.arpa/api/v1/info',
    'https://primary.home.arpa?token=example', 'https://primary.home.arpa#path',
  ]) {
    assert.deepEqual(otherHubMonitor(address, 'receiver.home.arpa'), { ok: false, reason: 'invalid' }, address)
  }
})
