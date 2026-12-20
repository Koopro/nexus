import assert from 'node:assert/strict'
import { test } from 'node:test'
import { backupCoverage, validCoveragePlans, validCoverageVolumes } from '../app/utils/backupCoverage.ts'

const NOW = Date.parse('2026-12-20T12:00:00Z')
const NOW_SEC = NOW / 1000
const disk = { name: 'media', created: '2026-12-10T12:00:00Z' }
const plan = (overrides = {}) => ({
  id: '00aa11bb', name: 'Media', node: 'first', items: [{ kind: 'volume', name: 'media' }],
  max_age_hours: 24, last: { ok: true }, last_success: NOW_SEC - 60,
  coverage_run: { started: NOW_SEC - 90, finished: NOW_SEC - 60 }, paused: false, ...overrides,
})
const row = (plans, volume = disk) => backupCoverage('first', [volume], plans, NOW)[0]

test('only an exact explicit volume on the same node is a match', () => {
  const unrelated = [
    plan({ node: 'second' }),
    plan({ items: [{ kind: 'volume', name: 'Media' }] }),
    plan({ items: [{ kind: 'stack', name: 'media' }] }),
    plan({ items: [{ kind: 'path', path: '/var/lib/docker/volumes/media/_data' }] }),
  ]
  assert.equal(row(unrelated).status, 'noPlan')
  assert.equal(row([...unrelated, plan()]).status, 'confirmed')
  assert.equal(row(null).reason, 'plansUnavailable')
})

test('no recorded run, a scope change and incomplete evidence are distinct', () => {
  assert.equal(row([plan({ last: null, last_success: null, coverage_run: null })]).status, 'noSuccess')
  assert.equal(row([plan({ last_success: null, coverage_run: null })]).status, 'unknown')
  assert.equal(row([plan({ coverage_run: null })]).reason, 'evidenceMissing')
  assert.equal(row([plan({ coverage_run: undefined })]).reason, 'evidenceMissing')
  assert.equal(row([plan({ last_success: NOW_SEC - 61 })]).reason, 'evidenceMissing')
  assert.equal(row([plan({ last_success: NOW_SEC + 1, coverage_run: { started: NOW_SEC, finished: NOW_SEC + 1 } })]).reason, 'evidenceMissing')
})

test('no confirmation for new or undated volume, or at an exact expiry boundary', () => {
  assert.equal(row([plan()], { ...disk, created: new Date(NOW - 90_000).toISOString() }).reason, 'olderThanVolume')
  assert.equal(row([plan()], { ...disk, created: new Date(NOW - 80_000).toISOString() }).reason, 'olderThanVolume')
  assert.equal(row([plan()], { ...disk, created: '2026-12-11' }).reason, 'volumeIdentity')
  assert.equal(row([plan()], { ...disk, created: null }).reason, 'volumeIdentity')
  const yesterday = NOW_SEC - 86400
  assert.equal(row([plan({ last_success: yesterday, coverage_run: { started: yesterday - 1, finished: yesterday } })]).reason, 'overdue')
})

test('a different plan can confirm when one matching plan is uncertain', () => {
  const a = plan({ coverage_run: null })
  const b = plan({ id: 'abcd1234', paused: true, max_age_hours: 0 })
  const r = row([a, b])
  assert.equal(r.status, 'confirmed')
  assert.equal(r.finished, b.last_success)
  assert.deepEqual(r.plans.map(p => p.id), [a.id, b.id])
})

test('missing or malformed source data never yields a false no-plan result', () => {
  assert.equal(validCoveragePlans([plan()]), true)
  assert.equal(validCoveragePlans([plan({ id: '../other' })]), false)
  assert.equal(validCoveragePlans([plan({ items: [{}] })]), false)
  assert.equal(validCoveragePlans([plan({ items: [{ kind: 'volume' }] })]), false)
  assert.equal(validCoveragePlans(null), false)
  assert.equal(validCoverageVolumes([disk]), true)
  assert.equal(validCoverageVolumes([{}]), false)
})
