import assert from 'node:assert/strict'
import { test } from 'node:test'
import { TIMELINE_LIMIT, timelineRows, visibleTimeline } from '../app/utils/machineTimeline.ts'

const clock = 1761530400

test('projects only safe fields and keeps incident/backup events scoped to the requested machine', () => {
  const unrelated = { machine: 'other', node: 'other' }
  const incidents = [{ machine: 'local', time: clock - 60, metric: 'container', firing: true, subject: 'medialib' }, { ...unrelated, metric: 'offline', firing: true, time: clock, subject: 'outside' }]
    .map(row => ({ ...row, message: 'raw-message-secret', ip: 'audit-ip' }))
  const updates = [
    { t: clock - 80, kind: 'updated', containers: ['medialib'], reason: 'raw-update-reason' },
    { t: clock - 100, kind: 'available', containers: ['available-not-change'] },
    { t: clock - 100, kind: 'held', containers: ['held-not-change'] },
  ]
  const backups = [
    { id: 'media-db', node: 'local', name: 'Media\u0000 database', destination: { password: 'raw-backup-secret' }, last: { ok: false, finished: clock - 100, items: [{ path: '/private/path' }], error: 'raw-backup-error' } },
    { ...unrelated, id: 'remote-db', last: { ok: true, finished: clock } },
    { id: '../audit', node: 'local', last: { ok: true, finished: clock } },
  ]
  const rows = timelineRows('local', { incidents, updates, backups, audit: [{ user: 'restricted-audit' }] })
  assert.deepEqual(rows.map(({ source, subject, link }) => [source, subject, link]), [
    ['incidents', 'medialib', '/alerts#alert-history'],
    ['updates', 'medialib', '/nodes/local/updates#update-history'],
    ['backups', 'Media database', '/backups/media-db#backup-history'],
  ])
  assert.doesNotMatch(JSON.stringify(rows), /raw-|audit|private|outside|held-not-change|available-not-change/)
})

test('filters by rolling window before cap and suppresses future or invalid timestamps', () => {
  const make = (t, source = 'incidents') => ({ t, source })
  const weekEdge = clock - 7 * 86400
  const rows = [
    make(clock + 1), make(NaN), make(clock - 1.5),
    make(clock - 86400), make(clock - 86401, 'backups'), make(weekEdge), make(weekEdge - 1),
  ]
  assert.deepEqual(visibleTimeline(rows, clock, 24, 'all').entries.map(e => e.t), [clock - 86400])
  assert.deepEqual(visibleTimeline(rows, clock, 168, 'backups').entries.map(e => e.t), [clock - 86401])
  assert.deepEqual(visibleTimeline(rows, clock, 168, 'all').entries.map(e => e.t), [clock - 86400, clock - 86401, weekEdge])
  const crowded = [...Array.from({ length: 101 }, (_, i) => make(clock - 100 + i)), make(clock - 240, 'backups')]
  const all = visibleTimeline(crowded, clock, 24, 'all')
  assert.equal(all.entries.length, TIMELINE_LIMIT)
  assert.equal(all.capped, true)
  assert.deepEqual(visibleTimeline(crowded, clock, 24, 'backups'), { entries: [crowded.at(-1)], capped: false })
})

test('orders actual instants across repeated DST wall-clock hours without inferring order for tied instants', () => {
  const first = Date.parse('2026-10-25T02:25:00+02:00') / 1000
  const second = Date.parse('2026-10-25T02:15:00+01:00') / 1000
  const rows = [{ t: first, key: 'first' }, { t: second, key: 'second' }, { t: second, key: 'tied' }]
  assert.deepEqual(visibleTimeline(rows, second, 24, 'all').entries.map(e => e.key), ['second', 'tied', 'first'])
})
