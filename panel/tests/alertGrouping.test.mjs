import assert from 'node:assert/strict'
import test from 'node:test'
import { groupedAlertRows } from '../app/utils/alertGrouping.ts'

const offline = { metric: 'offline', machine: 'storage', since: 1 }
const child = { metric: 'container', machine: 'app', since: 2, related_offline_machine: 'storage' }
const unrelated = { metric: 'memory', machine: 'app', since: 3 }

test('device alerts group only when enabled and keep their original entries', () => {
  const active = [child, offline, unrelated]
  assert.deepEqual(groupedAlertRows(active, true), [
    { alert: offline, children: [child] },
    { alert: unrelated, children: [] },
  ])
  assert.deepEqual(groupedAlertRows(active, false).map(row => row.alert), active)
  assert.deepEqual(active, [child, offline, unrelated])
})

test('children stay visible without an eligible parent in the current view', () => {
  assert.deepEqual(groupedAlertRows([child, unrelated], true).map(row => row.alert), [child, unrelated])
  const newer = { ...offline, since: 3 }
  assert.deepEqual(groupedAlertRows([newer, child], true).map(row => row.alert), [newer, child])
})
