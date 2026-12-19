import assert from 'node:assert/strict'
import { test } from 'node:test'
import { taggedImage, updateImpact, checkUpdateCoverage } from '../app/utils/updatePreflight.ts'

const image = 'official/proxy'
const rows = [
  { id: 'a', name: 'proxy-1', image: image + ':latest', compose_project: 'edge', state: 'running' },
  { id: 'b', name: 'web-1', image: 'web:2', compose_project: 'edge', state: 'exited' },
  { id: 'c', name: 'other-1', image: 'web:2', compose_project: 'other', state: 'running' },
  { id: 'd', name: 'proxy-2', image: image + ':edge', compose_project: null, state: 'running' },
]

test('includes affected whole stacks for manual image updates, not unrelated refs or services', () => {
  assert.deepEqual(updateImpact(rows, { kind: 'images', refs: [image] }).map(r => [r.id, r.direct, r.running]), [
    ['a', true, true], ['b', false, false],
  ])
  assert.deepEqual(updateImpact(rows, { kind: 'stack', name: 'edge' }).map(r => r.id), ['a', 'b'])
  assert.deepEqual(updateImpact(rows, { kind: 'container', id: 'a' }).map(r => r.id), ['a'])
  assert.deepEqual(updateImpact(rows, { kind: 'images', refs: [image + '@sha256:123'] }), [])
  assert.equal(taggedImage('registry:5000/app'), 'registry:5000/app:latest')
  assert.equal(taggedImage('registry:5000/app@sha256:123'), 'registry:5000/app@sha256:123')
})

test('only explicit matching volumes and monitors on the same node are evidence', () => {
  const volumes = ['data','db','cache'].map(name => ({ name, containers: ['proxy-1'], mountpoint: '/secret' }))
  const backup = (node, kind, name, last_success) => ({ node, items: [{ kind, name }], last_success, destination: { password: 'secret' } })
  const monitor = (node, container, type) => ({ node, container, type, status: 'up', name: 'Docker health', url: 'secret' })
  const covered = checkUpdateCoverage('local', rows[0], volumes, [
    backup('local', 'stack', 'db', 69), backup('elsewhere', 'volume', 'db', 80),
    backup('local', 'volume', 'data', 70), backup('local', 'volume', 'data', 90),
    backup('local', 'volume', 'data', 110), backup('local', 'volume', 'cache', null),
  ], [
    monitor('local', 'a', 'docker'), monitor('other', 'proxy-1', 'docker'), monitor('local', 'proxy-1', 'http'),
  ], 100)
  assert.deepEqual(covered.storage, [
    { name: 'data', result: 'recorded', last: 90 },
    { name: 'db', result: 'unlinked', last: null },
    { name: 'cache', result: 'noSuccess', last: null },
  ])
  assert.equal(covered.monitors.length, 1)
  assert.doesNotMatch(JSON.stringify(covered), /secret/)
})

test('failed reads cannot stand in for empty inventories', () => {
  assert.equal(checkUpdateCoverage('local', rows[0], null, null, null).volumesAvailable, false)
  const c = checkUpdateCoverage('local', rows[0], [{ name: 'data', containers: ['proxy-1'] }], null, null)
  assert.equal(c.storage[0].result, 'unavailable')
  assert.equal(c.monitorsAvailable, false)
})
