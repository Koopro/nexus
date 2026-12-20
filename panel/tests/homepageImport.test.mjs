import { test } from 'node:test'
import assert from 'node:assert/strict'
import { HOMEPAGE_SELECTION_LIMIT, homepagePreview, homepageWidgets } from '../app/utils/homepageImport.ts'

const row = (name, href, group = 'Test') => ({name, href, group, icon: 'fixture-not-copied', ping: true, key: 'fixture-not-copied'})

test('safe label projection and duplicate removal are exact, and selected widgets remain passive', () => {
  const result = homepagePreview({items: [row('  Media  ', 'https://MEDIA.lan/web/'), row('duplicate', 'https://media.lan/web/'), row('already exists', 'http://local.lan'), row('Backup', 'http://[fd00::1]:8000')]}, ['http://LOCAL.lan/'])
  assert.deepEqual(result, { items: [{name:'Media',href:'https://media.lan/web/',group:'Test'}, {name:'Backup',href:'http://[fd00::1]:8000/',group:'Test'}], limited:false })
  assert.deepEqual(homepageWidgets(result.items, new Set(['https://media.lan/web/'])), [{name:'Media',url:'https://media.lan/web/',icon:'local:letter',ping:false}])
})

test('credential-bearing, dynamic or malformed values are rejected', () => {
  const hrefs = ['javascript:example','//media.lan','http:media.lan','https:///media.lan','https://@media.lan','https://demo:fixture@media.lan','https://media.lan/?key=fixture','https://media.lan/#example','https://media.lan/{{VARIABLE}}','https://media.lan/white space','https://media.lan/\\path','https://media.lan/\n','https://%61.lan']
  assert.deepEqual(homepagePreview({items:hrefs.map(href => row('Label', href)).concat(row('bad\u202ename','https://safe.lan/'))}, []).items, [])
})

test('bounded preview and selection', () => {
  const x = homepagePreview({items:Array.from({length:60}, (_,i) => row(`App ${i}`, `http://host-${i}.lan/`))}, [])
  assert.equal(x.items.length, 48)
  assert.equal(x.limited, true)
  assert.equal(homepageWidgets(x.items, new Set(x.items.map(row => row.href))).length,HOMEPAGE_SELECTION_LIMIT)
})
