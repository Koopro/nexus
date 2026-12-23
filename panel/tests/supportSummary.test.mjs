import assert from 'node:assert/strict'
import { test } from 'node:test'
import { supportSummary } from '../app/utils/supportSummary.ts'

test('serializes only literal keys and narrowly typed values and never serializes input objects', () => {
  const raw = {
    hostname:'DO_NOT_EXPORT', name:'DO_NOT_EXPORT', token:'DO_NOT_EXPORT',
    os:'DO_NOT_EXPORT', ip:'DO_NOT_EXPORT', address:'DO_NOT_EXPORT', version:'1.0.0-alpha.11', arch:'aarch64',
    features: { docker:true, backup:false, power:'DO_NOT_EXPORT', unknown:'DO_NOT_EXPORT' },
    discovery: true,
    docker: {version:'29.1.3',api_version:'1.52',environ:['DO_NOT_EXPORT'],raw:'DO_NOT_EXPORT'},
    toJSON() { throw new Error('must never serialize input itself') },
  }
  const exact = supportSummary(raw, true)
  assert.ok(exact.endsWith('\n'))
  assert.doesNotMatch(exact,/DO_NOT_EXPORT|host_name|hostname|\btoken\b/)
  assert.deepEqual(JSON.parse(exact), {
    format:'nexus-diagnostic-summary-v1',connection:'reachable',nexus_version:'1.0.0-alpha.11',architecture:'aarch64',
    features:{docker:true,docker_manage:null,container_exec:null,database_browser:null,host_shell:null,power:null,services:null,backup:false,plugins:null,discovery:true},
    docker:{status:'reported',version:'29.1.3',api_version:'1.52'},
  })
})

test('omits arbitrary version suffixes, free-form architectures, malformed types and unavailable details', () => {
  const raw = { version:'1.2.3+secret-user',arch:'host-with-secret',discovery:1,docker:{version:'Docker version host-with-secret',api_version:'1.2\nDO_NOT_EXPORT'},features:Object.create({docker:true}) }
  const preview = supportSummary(raw,true)
  const parsed = JSON.parse(preview)
  assert.doesNotMatch(preview,/secret|DO_NOT_EXPORT/)
  assert.equal(parsed.nexus_version,null)
  assert.equal(parsed.architecture,null)
  assert.equal(parsed.features.docker,null)
  assert.equal(parsed.features.discovery,null)
  const offline = JSON.parse(supportSummary({version:'1.2.3',arch:'arm',features:{docker:true}},false))
  assert.equal(offline.connection,'unavailable')
  assert.equal(offline.nexus_version,null)
  assert.ok(Object.values(offline.features).every(value=>value === null))
})
