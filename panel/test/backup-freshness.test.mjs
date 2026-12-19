import { strict as assert } from 'node:assert'
import { test } from 'node:test'
import { backupFreshness } from '../app/composables/useBackups.ts'

const now = 1_800_000_000_000
const hour = 3600
const nowSeconds = now / 1000
const plan = { max_age_hours: 2, last_success: nowSeconds - hour }

test('freshness expires precisely at the chosen threshold', () => {
  assert.equal(backupFreshness(plan, true, now), 'current')
  assert.equal(backupFreshness(plan, true, now + 3600000), 'overdue')
})

test('being offline or having inconclusive data never looks current', () => {
  assert.equal(backupFreshness(plan, false, now), 'unknown')
  assert.equal(backupFreshness({ ...plan, last_success: undefined }, true, now), 'unknown')
  assert.equal(backupFreshness({ ...plan, last_success: nowSeconds + 1 }, true, now), 'unknown')
  assert.equal(backupFreshness({ ...plan, last_success: null }, true, now), 'noSuccess')
})

test('monitoring is opt-in and does not depend on scheduler state', () => {
  assert.equal(backupFreshness({ ...plan, max_age_hours: 0 }, false, now), 'off')
  assert.equal(backupFreshness({ ...plan, paused: true }, true, now), 'current')
})
