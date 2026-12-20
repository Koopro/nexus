import { test } from 'node:test'
import assert from 'node:assert/strict'
import { buildVisual, newVisualService } from '../app/utils/composeVisual.ts'
import { liveComparison, livePlan } from '../app/utils/composeLive.ts'

const draft = opts => buildVisual([
  { ...newVisualService('jellyfin'), image: 'jellyfin/jellyfin:10.11.0',
    ports: [{ host: '8096', target: '8096', protocol: 'tcp', all: false }],
    mounts: [{ name: 'cache', target: '/cache', readonly: true }], ...opts },
]).text
const project = 'media'
const plan = () => livePlan(project, draft(), false)
const running = () => ({
  state: 'running', image: 'jellyfin/jellyfin:10.11.0',
  ports: [{ host_ip: '127.0.0.1', published: 8096, target: 8096, protocol: 'tcp' }],
  volumes: [{ name: 'media_cache', target: '/cache', read_only: true }],
})
const snapshot = service => ({ project, services: { jellyfin: service } })

test('matches only supported saved image strings and exact published ports/project volumes', () => {
  assert.deepEqual(liveComparison(project, plan(), snapshot(running())), [
    { service: 'jellyfin', state: 'matches', fields: [] },
  ])
  const changed = running()
  changed.image = 'jellyfin/jellyfin:10.10.0'
  changed.ports[0].host_ip = '0.0.0.0'
  changed.volumes[0].read_only = false
  const report = liveComparison(project, plan(), snapshot(changed))
  assert.equal(report[0].state, 'changed')
  assert.deepEqual(report[0].fields, [
    { name: 'image', saved: ['jellyfin/jellyfin:10.11.0'], observed: ['jellyfin/jellyfin:10.10.0'] },
    { name: 'ports', saved: ['127.0.0.1:8096 → 8096/tcp'], observed: ['0.0.0.0:8096 → 8096/tcp'] },
    { name: 'volumes', saved: ['media_cache → /cache (ro)'], observed: ['media_cache → /cache'] },
  ])
})

test('custom YAML, environment files, and inline environments are not projected', () => {
  assert.equal(livePlan(project, 'services:\n  jellyfin:\n    image: jellyfin/jellyfin', false), null)
  assert.equal(livePlan(project, draft(), true), null)
  assert.equal(livePlan(project, draft({ env: 'TOKEN=secret-data' }), false), null)
  assert.equal(livePlan(project, draft({ env: 'TOKEN=secret-data' }).replace('"environment"', '"environmen\\u0074"'), false), null)
})

test('wrong project, incomplete response, idle and unsupported data never look matched', () => {
  assert.equal(liveComparison(project, plan(), { ...snapshot(running()), project: 'media-other' }), null)
  assert.equal(liveComparison(project, plan(), { project, services: null }), null)
  assert.equal(liveComparison(project, plan(), { project, services: { 'forged/name': running() } }), null)
  assert.equal(liveComparison(project, plan(), { project, services: {} })[0].state, 'notObserved')
  assert.equal(liveComparison(project, plan(), snapshot({ state: 'not_running' }))[0].state, 'notRunning')
  assert.equal(liveComparison(project, plan(), snapshot({ state: 'unknown' }))[0].state, 'uncertain')
  const absentPorts = { ...running(), ports: null }
  assert.equal(liveComparison(project, plan(), snapshot(absentPorts))[0].state, 'uncertain')
  assert.deepEqual(liveComparison(project, plan(), snapshot(absentPorts))[0].fields[0].observed, null)
})

test('extra running service reported, non-comparable data never serialized to comparison', () => {
  const snapshotData = {
    project,
    services: {
      jellyfin: { ...running(), image: 'user:pw@internal/image', volumes: [{ name: 'media2_cache', target: '/not-project', read_only: false }], command: 'secret-command' },
      obsolete: running(),
      stopped: { state: 'not_running' },
    },
  }
  const actual = liveComparison(project, plan(), snapshotData)
  assert.deepEqual(actual.map(r => [r.service, r.state]), [['jellyfin', 'uncertain'], ['obsolete', 'extra']])
  assert.doesNotMatch(JSON.stringify(actual), /secret-command|pw@|not-project|media2_cache/)
})
