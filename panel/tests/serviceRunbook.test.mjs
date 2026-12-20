import assert from 'node:assert/strict'
import { test } from 'node:test'
import { runbookUrl, validRunbookDraft } from '../app/utils/serviceRunbook.ts'

test('only complete HTTP(S) links without credentials reach href', () => {
  assert.equal(runbookUrl('https://docs.example.test/ops?q=backup#restore')?.host, 'docs.example.test')
  assert.equal(runbookUrl('http://nas.local:8080/help')?.host, 'nas.local:8080')
  for (const url of [
    'javascript:alert(1)', 'data:text/html,test', 'file:///etc/hosts', '//example.test',
    'https:example.test', 'https:///example.test', 'https://user:pass@example.test',
    'https://@example.test', 'https://good.test\\@other.test', ' https://example.test',
    'https://exa\nmple.test', 'https://example.test/a b', 'https://',
  ]) assert.equal(runbookUrl(url), null, JSON.stringify(url))
})

test('permits explicit removal but rejects invalid rows and oversized UTF-8 fields', () => {
  const draft = { instructions: '', steps: [], links: [] }
  assert.ok(validRunbookDraft(draft))
  assert.ok(validRunbookDraft({ ...draft, instructions: 'One\nTwo', steps: ['Check status'] }))
  assert.ok(!validRunbookDraft({ ...draft, instructions: 'é'.repeat(801) }))
  assert.ok(!validRunbookDraft({ ...draft, steps: [' '] }))
  assert.ok(!validRunbookDraft({ ...draft, steps: Array(11).fill('Check') }))
  assert.ok(!validRunbookDraft({ ...draft, links: [{ label: '', url: 'https://example.test' }] }))
  assert.ok(!validRunbookDraft({ ...draft, links: [{ label: 'Docs', url: 'javascript:alert(1)' }] }))
})
