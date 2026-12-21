import assert from 'node:assert/strict'
import test from 'node:test'
import { parseDockerStatus } from '../app/utils/dockerStatus.ts'

test('reads the length of time and health note', () => {
  assert.deepEqual(parseDockerStatus('Up 5 minutes (healthy)'), { state: 'up', ago: { n: 5, unit: 'minute' }, note: 'healthy' })
  assert.deepEqual(parseDockerStatus('Up About an hour (health: starting)'), { state: 'up', ago: { n: 1, unit: 'hour' }, note: 'starting' })
  assert.deepEqual(parseDockerStatus('Up Less than a second'), { state: 'up', ago: { n: 1, unit: 'second' } })
  assert.deepEqual(parseDockerStatus('Up 2 weeks (Paused)'), { state: 'up', ago: { n: 2, unit: 'week' }, note: 'paused' })
})

test('reads exit codes', () => {
  assert.deepEqual(parseDockerStatus('Exited (137) 3 days ago'), { state: 'exited', code: 137, ago: { n: 3, unit: 'day' } })
  assert.deepEqual(parseDockerStatus('Restarting (1) 4 seconds ago'), { state: 'restarting', code: 1, ago: { n: 4, unit: 'second' } })
  assert.deepEqual(parseDockerStatus('Created'), { state: 'created' })
})

test('leaves unknown text alone', () => {
  for (const text of ['', 'Removal In Progress', 'Up a while', 'Up 5 minutes (something)']) assert.equal(parseDockerStatus(text), null)
})
