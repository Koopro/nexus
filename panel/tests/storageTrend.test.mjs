import { test } from 'node:test'
import assert from 'node:assert/strict'
import { MAX_TREND_DISKS, observedStorageTrend, updateStorageTrend } from '../app/utils/storageTrend.ts'

const MIB = 1024 ** 2
const initial = 1_767_000_000
const disk = (used = 200, changes = {}) => ({ name: '/dev/sda1', mount: '/', fs: 'ext4', total: 1024 * MIB, available: (1024 - used) * MIB, removable: false, ...changes })
const snap = (elapsed, d, changes = {}) => ({ id: 'local', timestamp: initial + elapsed, observedAt: (initial + elapsed) * 1000, uptime: 3600 + elapsed, disks: [d], ...changes })
const feed = (state, elapsed, d = disk(), changes = {}, now = (initial + elapsed) * 1000) => updateStorageTrend(state, [snap(elapsed, d, changes)], now)
const sequence = (used, end = 60) => {
  let series = new Map()
  for (let t = 0; t <= end; t += 4) series = feed(series, t, disk(used(t)))
  return series
}

test('requires independent readings over a minute; gives measured bytes, not a forecast', () => {
  assert.equal(observedStorageTrend(sequence(t => 200 + t * 2, 56), 'local', disk()), null)
  const growing = sequence(t => 200 + t * 2, 64)
  assert.deepEqual(observedStorageTrend(growing, 'local', disk()), { direction: 'growing', delta: 128 * MIB, minutes: 1 })
  assert.deepEqual(observedStorageTrend(sequence(t => 300 - t * 2, 64), 'local', disk()), { direction: 'shrinking', delta: -128 * MIB, minutes: 1 })
  assert.equal(observedStorageTrend(sequence(t => 200 + t / 4, 64), 'local', disk()).direction, 'stable')
})

test('unavailable, duplicate/stale, missing, rebooted, changed and ambiguous identities reset continuity', () => {
  const complete = sequence(() => 200, 64)
  assert.equal(observedStorageTrend(updateStorageTrend(complete, [], initial * 1000 + 68000), 'local', disk()), null)
  assert.equal(observedStorageTrend(feed(complete, 68, disk(), { disks: [] }), 'local', disk()), null)
  assert.equal(observedStorageTrend(feed(complete, 88, disk(), { timestamp: initial + 64, uptime: 3664 }), 'local', disk()), null)
  assert.equal(observedStorageTrend(feed(complete, 68, disk(), { uptime: 3 }), 'local', disk()), null)
  assert.equal(observedStorageTrend(feed(complete, 100), 'local', disk()), null)
  assert.equal(observedStorageTrend(feed(complete, 68, disk(), { timestamp: initial + 60 }), 'local', disk()), null)
  assert.equal(observedStorageTrend(feed(complete, 68, disk(), { timestamp: initial + 68 }, initial * 1000 + 95000), 'local', disk()), null)
  assert.equal(observedStorageTrend(feed(complete, 68, disk(), { disks: [disk(), disk()] }), 'local', disk()), null)
  for (const changed of [{ removable: true }, { fs: 'xfs' }, { name: '/dev/sdb1' }, { total: 512 * MIB, available: 2 * MIB }, { available: -1 }]) {
    assert.equal(observedStorageTrend(feed(complete, 68, disk(200, changed)), 'local', disk(200, changed)), null)
  }
})

test('bounded filesystems and time; an unrelated machine cannot donate data', () => {
  const disks = Array.from({ length: 250 }, (_, i) => disk(200, { name: `/dev/${i}`, mount: `/disk-${i}` }))
  const s = updateStorageTrend(new Map(), [snap(0, disk(), { disks })], initial * 1000)
  assert.equal(s.get('local').disks.size, MAX_TREND_DISKS)
  const many = sequence(t => 200 + (t % 8) * 32, 4000)
  const points = [...many.get('local').disks.values()][0].points
  assert.ok(points.length <= 61 && points.at(-1).t - points[0].t <= 1800)
  assert.equal(observedStorageTrend(many, 'other', disk()), null)
})
