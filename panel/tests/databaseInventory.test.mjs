import { strict as assert } from 'node:assert'
import { test } from 'node:test'
import { databaseEngine, databaseLinks, databaseState } from '../app/utils/databaseInventory.ts'

test('recognizes official Docker Hub images including tags and digests, not custom images', () => {
  for (const image of ['postgres', 'postgres:17', 'postgres:17@sha256:abc', 'docker.io/library/postgres:17'])
    assert.equal(databaseEngine(image), 'postgresql')
  for (const image of ['mongo:8', 'index.docker.io/library/mongo@sha256:abc'])
    assert.equal(databaseEngine(image), 'mongodb')
  for (const image of ['registry.internal:5000/postgres', 'myteam/mongo:8', 'mongo-express', 'postgres-backup', 'redis'])
    assert.equal(databaseEngine(image), null)
})

test('docker health and offline state are separate from mere running state', () => {
  assert.equal(databaseState({ state: 'running', status: 'Up 2 hours (healthy)' }, true), 'running')
  assert.equal(databaseState({ state: 'running', status: 'Up 1 second (health: starting)' }, true), 'starting')
  assert.equal(databaseState({ state: 'running', status: 'Up 2 hours (unhealthy)' }, true), 'unhealthy')
  assert.equal(databaseState({ state: 'running', status: 'Up 2 hours (healthy)' }, false), 'unknown')
  assert.equal(databaseState({ state: 'exited', status: 'Exited (0) 2 hours ago' }, true), 'stopped')
  assert.equal(databaseState({ state: 'exited', status: 'Exited (1) 2 hours ago' }, true), 'unhealthy')
  assert.equal(databaseState({ state: 'exited', status: 'Exited (143) 2 hours ago' }, true), 'stopped')
  assert.equal(databaseState({ state: 'paused', status: '' }, true), 'paused')
})

test('only links to valid inventory routes', () => {
  const id = 'a'.repeat(64)
  assert.deepEqual(databaseLinks('node-1', { id, compose_project: 'media-db' }), {
    container: `/nodes/node-1/containers/${id}`, stack: '/nodes/node-1/stacks/media-db',
  })
  assert.equal(databaseLinks('node-1', { id, compose_project: '../settings' }).stack, null)
  assert.equal(databaseLinks('node-1', { id: '..', compose_project: null }), null)
})
