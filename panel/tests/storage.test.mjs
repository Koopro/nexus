import { test } from 'node:test'
import assert from 'node:assert/strict'
import { diskCapacity, dockerStorageBytes } from '../app/utils/storage.ts'

test('available capacity, not a naive total across devices, drives the pressure states', () => {
  const part = available => diskCapacity({ total: 1000, available })
  assert.equal(part(1000).level, 'normal')
  assert.equal(part(201).level, 'normal')
  assert.equal(part(200).level, 'warning')
  assert.equal(part(101).displayed, 89)
  assert.equal(part(100).level, 'critical')
  assert.deepEqual(part(0),{used:1000,available:0,percent:100,displayed:100,level:'critical'})
})

test('incomplete or invalid mount capacity is not interpreted as healthy', () => {
  for (const [total,available] of [[0,0],[100,-1],[100,101],[100,undefined],[Infinity,0]]) {
    assert.equal(diskCapacity({total,available}),null)
  }
})

test('unknown Docker byte statistics stay unknown rather than reading zero', () => {
  assert.equal(dockerStorageBytes(-1),null)
  assert.equal(dockerStorageBytes(undefined),null)
  assert.equal(dockerStorageBytes(0),0)
})
