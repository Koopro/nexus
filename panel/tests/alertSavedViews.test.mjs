import assert from 'node:assert/strict'
import { test } from 'node:test'
import { alertViewKey, filterAlertRows, MAX_ALERT_VIEWS, readAlertViews, safeAlertView } from '../app/utils/alertSavedViews.ts'

test('allows only local scope, bounded view fields, and exact account keys', () => {
  const valid = { machine: 'lab1.dev-b', status: 'open', label: ' Local ' }
  assert.deepEqual(safeAlertView({ ...valid, endpoint: 'https://private', secret: 'private' }), { ...valid, label: 'Local' })
  for (const bad of [{ machine: '../hosts' }, { machine: 'http://host' }, { label: '\u202emap' }, { label: '✨'.repeat(49) }, { status: 'down' }]) {
    assert.equal(safeAlertView({ ...valid, ...bad }), null)
  }
  assert.notEqual(alertViewKey('user-one'), alertViewKey('user-two'))
  assert.equal(alertViewKey(''), null)
  assert.equal(alertViewKey('account/x'), null)
})

test('drops malformed, duplicate and excessive saved entries', () => {
  assert.deepEqual(readAlertViews('{'), [])
  assert.deepEqual(readAlertViews('"not an array"'), [])
  assert.deepEqual(readAlertViews(' '.repeat(12_289)), [])
  const row = { machine: '', status: 'open', label: 'Machine' }
  assert.deepEqual(readAlertViews(JSON.stringify([row, row, null, { ...row, status: 'x' }])), [row])
  assert.equal(readAlertViews(JSON.stringify(Array.from({ length: 60 }, (_, i) => ({ ...row, label: String(i) })))).length, MAX_ALERT_VIEWS)
})

test('applies exact machine identity and distinguishes active from recovered history', () => {
  const local = { machine: 'local' }
  const remote = { machine: 'local-2' }
  const down = { ...local, firing: true }
  const up = { ...local, firing: false }
  const all = [local, remote]
  const history = [down, up, { ...remote, firing: false }]
  assert.deepEqual(filterAlertRows(all, history, { machine: '', status: 'all' }), { active: all, history })
  assert.deepEqual(filterAlertRows(all, history, { machine: 'local', status: 'open' }), { active: [local], history: [] })
  assert.deepEqual(filterAlertRows(all, history, { machine: 'local', status: 'recovered' }), { active: [], history: [up] })
})
