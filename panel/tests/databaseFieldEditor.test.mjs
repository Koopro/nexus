import assert from 'node:assert/strict'
import { test } from 'node:test'
import { changedFrom, draftFor, editableValue, encodedDraft, matchingField } from '../app/utils/databaseFieldEditor.ts'

test('text has no input quotes and safely round-trips quotes or special characters; boolean stays typed', () => {
  const draft = draftFor('"existing"', false)
  assert.deepEqual(draft, { mode:'text', text:'existing', checked:false })
  draft.text = 'He said "yes"\n✓'
  assert.equal(JSON.parse(encodedDraft(draft,false)), draft.text)
  const bool = draftFor('false', true)
  assert.equal(bool.mode,'boolean')
  assert.equal(bool.checked,false)
  bool.checked = true
  assert.equal(encodedDraft(bool,true),'true')
  assert.equal(changedFrom('"same"', '"s\\u0061me"'), false)
})

test('JSON editing keeps exact large numbers; rejects objects, arrays and excessive UTF-8 bytes', () => {
  const number = '9007199254740993123'
  assert.equal(encodedDraft(draftFor(number,false),false),number)
  assert.equal(changedFrom(number,'9007199254740993124'),true)
  assert.equal(encodedDraft(draftFor('null',false),false),'null')
  const long = '{"$numberLong":"9223372036854775807"}'
  assert.equal(encodedDraft(draftFor(long,true),true),long)
  for(const raw of ['[]','{"nested":true}','{"$numberInt":"x"}','{"$numberInt":5}','{"$numberInt":"5","extra":false}']) assert.equal(editableValue(raw,true),false,raw)
  assert.equal(editableValue(long,false),false)
  assert.equal(encodedDraft({mode:'text',text:'€'.repeat(1400),checked:false},false),null)
})

test('conflict reload accepts only the exact row identity and an existing scalar field', () => {
  const rows = [
    {key:'id',id:'"same-id"',fields:{title:'"newer value"', json:'{}', nullValue:'null'}},
    {key:'different',id:'"same-id"',fields:{title:'"different row shape"'}},
    {key:'id',id:'"different-id"',fields:{title:'"different row"'}},
  ]
  const base = {key:'id',id:'"same-id"'}
  assert.equal(matchingField(rows,base,'title',false),'"newer value"')
  assert.equal(matchingField(rows,base,'nullValue',false),'null')
  for(const field of ['json','missing','constructor']) assert.equal(matchingField(rows,base,field,false),null)
})
