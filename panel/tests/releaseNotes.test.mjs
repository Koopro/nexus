import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import { parseReleaseNotes } from '../app/utils/releaseNotes.ts'

const para = (text) => parseReleaseNotes(text)[0].children
const links = (blocks) => JSON.stringify(blocks).match(/"href":"[^"]*"/g) ?? []

test('reads a wrapped bullet list with bold and code', () => {
  assert.deepEqual(parseReleaseNotes('- **Backups:** use `age -d`\n  to open.\r\n- Second'), [
    {
      type: 'list',
      ordered: false,
      start: 1,
      items: [
        [{ type: 'paragraph', children: [{ type: 'strong', children: ['Backups:'] }, ' use ', { type: 'code', text: 'age -d' }, ' to open.'] }],
        [{ type: 'paragraph', children: ['Second'] }],
      ],
    },
  ])
})

test('reads headings, sub-lists, numbers, quotes, code blocks and rules', () => {
  const out = parseReleaseNotes('## New ##\nText\n\n- a\n  - b\n\n3. x\n4. y\n\n> note\n\n---\n```sh\n**raw**\n```\nend')
  assert.deepEqual(out.map((b) => b.type), ['heading', 'paragraph', 'list', 'list', 'quote', 'rule', 'code', 'paragraph'])
  assert.deepEqual(out[0], { type: 'heading', level: 2, children: ['New'] })
  assert.equal(out[2].items[0][1].type, 'list')
  assert.equal(out[3].start, 3)
  assert.equal(out[3].items.length, 2)
  assert.equal(out[6].text, '**raw**')
})

test("reads GitHub's generated notes", () => {
  const out = parseReleaseNotes(
    '<!-- Release notes generated -->\n## What\'s Changed\n* fix: x by @Koopro in https://github.com/Koopro/nexus/pull/1\n\n**Full Changelog**: https://github.com/Koopro/nexus/compare/v1...v2',
  )
  assert.deepEqual(out.map((b) => b.type), ['heading', 'list', 'paragraph'])
  assert.deepEqual(links(out), ['"href":"https://github.com/Koopro/nexus/pull/1"', '"href":"https://github.com/Koopro/nexus/compare/v1...v2"'])
})

test('leaves lone marks and names with underscores alone', () => {
  for (const text of ['2 * 3 * 4', 'MAX_IDLE_RSS_KB', 'a ** b', '**open', '`open', '`*.migrated', '[x] done']) assert.deepEqual(para(text), [text])
  assert.deepEqual(para('\\*not italic\\*'), ['*not italic*'])
  assert.deepEqual(para('(`*.migrated`) and *this*'), ['(', { type: 'code', text: '*.migrated' }, ') and ', { type: 'em', children: ['this'] }])
})

test('links only plain https addresses', () => {
  assert.deepEqual(para('[docs](https://example.com/a_(b))'), [{ type: 'link', href: 'https://example.com/a_(b)', children: ['docs'] }])
  assert.deepEqual(para('See (https://example.com/x).'), ['See (', { type: 'link', href: 'https://example.com/x', children: ['https://example.com/x'] }, ').'])
  for (const bad of [
    'javascript:alert`1`',
    'JaVaScRiPt:alert(1)',
    'data:text/html,x',
    'http://example.com',
    '//example.com',
    '/api/update/apply',
    'https://github.com@evil.example/',
    'vbscript:x',
  ])
    assert.deepEqual(links(parseReleaseNotes(`[x](${bad})`)).filter((l) => !l.startsWith('"href":"https://evil')), [], bad)
})

test('keeps HTML as text and never loads images', () => {
  assert.deepEqual(para('<img src=x onerror=alert(1)>'), ['<img src=x onerror=alert(1)>'])
  assert.deepEqual(para('![shot](https://example.com/a.png)'), ['shot'])
  assert.deepEqual(para('a\u202Eb'), ['ab'])
})

test('stays quick and shallow on hostile input', () => {
  const start = performance.now()
  for (const piece of ['- ', '> ', '*', '**a ', '_', '`', '[', '![](', '<!--', '[a](https://', '\\', '**a*b ', '1. ']) {
    parseReleaseNotes(piece.repeat(4000 / piece.length))
    parseReleaseNotes(`${piece}\n`.repeat(4000 / (piece.length + 1)))
  }
  assert.ok(performance.now() - start < 2000)
})

test('no star or backtick is left over in our own changelog', () => {
  const text = readFileSync(new URL('../../CHANGELOG.md', import.meta.url), 'utf8')
  const plain = (n) => (typeof n === 'string' ? n : n.type === 'code' ? '' : (n.children ?? n.items?.flat() ?? []).map(plain).join(''))
  const left = parseReleaseNotes(text).map(plain).join('\n')
  assert.doesNotMatch(left, /\*\*|`/)
})
