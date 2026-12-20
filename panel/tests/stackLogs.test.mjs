import { test } from 'node:test'
import assert from 'node:assert/strict'
import { appendStackLogBuffer, selectStackLogs, StackLogDecoder, stackLogLimits, stackLogSources } from '../app/utils/stackLogs.ts'

const factory = (key = 'a') => ({ id: key.repeat(64), service: 'jellyfin', name: 'media-jellyfin-1', state: 'running' })
const bytes = s => new TextEncoder().encode(s).buffer
const match = (text, clipped = false) => ({ text, clipped })

test('offers only named running containers on the requested stack, caps selections, uses exact IDs', () => {
  const valid = factory()
  const stack = { name: 'media', containers: [valid,
    { ...factory('b'), state: 'exited' }, { ...factory('c'), service: '/' },
    { ...factory('d'), id: 'd'.repeat(12) }, { ...factory('e'), name: '<img>' }, valid] }
  const sources = stackLogSources('media', stack)
  assert.deepEqual(sources, [{ id: valid.id, service: valid.service, name: valid.name },
    { id: 'e'.repeat(64), service: valid.service, name: 'e'.repeat(12) }])
  assert.deepEqual(stackLogSources('notmedia', stack), [])
  assert.equal(selectStackLogs(sources, ['b'.repeat(64)]), null)
  assert.equal(selectStackLogs(sources, ['a'.repeat(63)]), null)
  assert.equal(selectStackLogs(sources, [valid.id, valid.id]), null)
  assert.equal(selectStackLogs(sources, Array.from({ length: 5 }, (_, i) => String(i).repeat(64))), null)
  assert.equal(selectStackLogs(sources, [valid.id])[0].id, valid.id)
})

test('lines, CRLF and split UTF-8 bytes stay correctly sourced', () => {
  const a = new StackLogDecoder()
  const b = new StackLogDecoder()
  const parts = bytes('🪄 ready\r\nnext\ntrailing')
  assert.deepEqual(a.read(parts.slice(0, 2)), [])
  assert.deepEqual(b.read(bytes('postgres started\n')), [match('postgres started')])
  assert.deepEqual(a.read(parts.slice(2)), [match('🪄 ready'), match('next')])
  assert.deepEqual(a.finish(), [match('trailing')])
})

test('line/frame bounds and control stripping, discarded chunks cannot stitch fragments', () => {
  const decoder = new StackLogDecoder()
  assert.deepEqual(decoder.read(bytes('prefix\u001b[31mred\u001b[0m\u202e plain\n')), [match('prefixred plain')])
  assert.deepEqual(decoder.read(bytes('q'.repeat(stackLogLimits.line + 1))), [])
  assert.deepEqual(decoder.read(bytes('continued\n')), [match('q'.repeat(stackLogLimits.line), true)])
  assert.deepEqual(decoder.read(bytes('partial')), [])
  assert.deepEqual(decoder.read(new ArrayBuffer(stackLogLimits.frame + 1)), [match('', true)])
  assert.deepEqual(decoder.read(bytes('new\n')), [match('new')])
  decoder.read(bytes('discard'))
  decoder.discard()
  assert.deepEqual(decoder.finish(), [])
})

test('a newline-dense frame projects only the most recent rows and a clipped marker', () => {
  const d = new StackLogDecoder()
  d.read(bytes('old partial'))
  const result = d.read(bytes('\n'.repeat(6000) + 'recent\ntrailing'))
  assert.equal(result.length, stackLogLimits.lines)
  assert.deepEqual(result[0], match('', true))
  assert.deepEqual(result.at(-1), match('recent'))
  assert.deepEqual(d.finish(), [match('trailing')])
})

test('buffer retains newest lines only and does not mutate prior snapshots', () => {
  const original = [0, 1, 2]
  const added = Array.from({ length: 405 }, (_, i) => i + 3)
  assert.deepEqual(appendStackLogBuffer(original, added), added.slice(-stackLogLimits.lines))
  assert.deepEqual(original, [0, 1, 2])
  assert.deepEqual(appendStackLogBuffer(original, [3]), [0, 1, 2, 3])
})
