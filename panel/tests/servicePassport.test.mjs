import assert from 'node:assert/strict'
import { test } from 'node:test'
import { linkKey, serviceKey, serviceState, volumePlans } from '../app/utils/servicePassport.ts'

test('uses stable Compose identities and separates same-name services on different hosts', () => {
  const id = 'a'.repeat(64)
  const service = serviceKey(id, 'media-stack', 'database')
  assert.equal(service, 'compose:media-stack:database')
  assert.equal(serviceKey('b'.repeat(64), 'media-stack', 'database'), service)
  assert.equal(serviceKey(id), `container:${id}`)
  assert.equal(serviceKey(id, '../invalid', 'database'), `container:${id}`)
  assert.equal(serviceKey('bad'), null)
  assert.notEqual(linkKey({ kind: 'service', node: 'first', id: service }), linkKey({ kind: 'service', node: 'second', id: service }))
})

test('partial, unavailable and unhealthy replicas do not look all up', () => {
  const active = { state: 'running', status: 'Up (healthy)' }
  const stopped = { state: 'exited', status: 'Exited (0)' }
  assert.equal(serviceState([active, active]), 'running')
  assert.equal(serviceState([active, stopped]), 'partial')
  assert.equal(serviceState([stopped]), 'stopped')
  assert.equal(serviceState([{ state: 'running', status: 'Up (unhealthy)' }]), 'unhealthy')
  assert.equal(serviceState([{ state: 'running', status: 'Up (health: starting)' }]), 'unknown')
  assert.equal(serviceState([]), 'unknown')
})

test('stack-file backups, path items and same-name volumes on another machine never count', () => {
  const plan = (id, node, kind, value) => ({ id, node, items: [{ kind, ...(kind === 'path' ? { path: value } : { name: value }) }] })
  const inventory = [
    plan('match', 'local', 'volume', 'media-data'),
    plan('stack', 'local', 'stack', 'media-data'),
    plan('folder', 'local', 'path', '/var/lib/docker/volumes/media-data/_data'),
    plan('same-name-other-host', 'other', 'volume', 'media-data'),
    plan('wrong-case', 'local', 'volume', 'MEDIA-DATA'),
  ]
  assert.deepEqual(volumePlans(inventory, 'local', 'media-data').map(p => p.id), ['match'])
})
