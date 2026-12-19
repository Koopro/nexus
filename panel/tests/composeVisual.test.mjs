import { test } from 'node:test'
import assert from 'node:assert/strict'
import { buildVisual, newVisualService, readVisual, reviewVisual } from '../app/utils/composeVisual.ts'

const svc = (name = 'web', image = 'nginx:stable-alpine', extras = {}) => ({ ...newVisualService(name), image, ...extras })

test('Compose form generates two services with no ports, privilege or bind mounts by default', () => {
  const built = buildVisual([svc(), svc('cache', 'redis:7-alpine')])
  const model = JSON.parse(built.text)
  assert.deepEqual(built.issues, [])
  assert.deepEqual(Object.keys(model.services), ['web', 'cache'])
  assert.deepEqual(model.services.web, { image: 'nginx:stable-alpine', security_opt: ['no-new-privileges:true'] })
  assert.deepEqual(readVisual(built.text, ''), model)
})

test('port remains loopback by default; named volume and service network are explicit', () => {
  const built = buildVisual([svc('web', 'nginx:stable-alpine', {
    ports: [{ host: '8080', target: '80', protocol: 'tcp', all: false }],
    mounts: [{ name: 'cache', target: '/data', readonly: true }],
    networks: 'app',
  })])
  const model = readVisual(built.text, '')
  assert.ok(model)
  assert.equal(model.services.web.ports[0].host_ip, '127.0.0.1')
  assert.deepEqual(model.volumes, { cache: {} })
  assert.deepEqual(model.networks, { app: {} })
  assert.deepEqual(model.services.web.volumes[0], { type: 'volume', source: 'cache', target: '/data', read_only: true })
})

test('structured values cannot add directives, merge keys, interpolation or host paths', () => {
  for (const service of [
    svc('web\n  privileged: true'),
    svc('web', '${REGISTRY}/nginx'),
    svc('web', 'nginx\nprivileged:true'),
    svc('web', 'nginx', { mounts: [{ name: '/etc', target: '/data', readonly: true }] }),
    svc('web', 'nginx', { mounts: [{ name: 'data', target: '/data/../bad', readonly: true }] }),
    svc('web', 'nginx', { ports: [{ host: '0', target: '80', protocol: 'tcp', all: true }] }),
    svc('web', 'nginx', { env: 'TOKEN=one\nTOKEN=two' }),
  ]) assert.equal(buildVisual([service]).text, '')
})

test('manual YAML and non-form JSON never silently round-trip', () => {
  assert.equal(readVisual('services:\n  web:\n    image: nginx', ''), null)
  const { text } = buildVisual([svc()])
  assert.equal(readVisual(text, 'IMAGE=nginx'), null)
  for (const directive of [
    model => { model.services.web.privileged = true },
    model => { model.include = ['config.yaml'] },
    model => { model.services.web.network_mode = 'host' },
    model => { model.services.web.volumes = [{ type: 'bind', source: '/tmp', target: '/data' }] },
  ]) {
    const model = JSON.parse(text)
    directive(model)
    assert.equal(readVisual(JSON.stringify(model, null, 2), ''), null)
  }
  assert.equal(readVisual(text.replace('"image": "nginx:stable-alpine"', '"image": "other",\n      "image": "nginx:stable-alpine"'), ''), null)
})

test('review reports port addition and changed image without any environment values or names', () => {
  const a = readVisual(buildVisual([svc('web', 'nginx:1', { env: 'TOKEN_EXAMPLE=secret-before' })]).text, '')
  const b = readVisual(buildVisual([svc('web', 'nginx:2', {
    env: 'TOKEN_EXAMPLE=secret-next-$NAME-${NAME}-$$',
    ports: [{ host: '8080', target: '80', protocol: 'tcp', all: true }],
  })]).text, '')
  const review = reviewVisual(a, b)
  assert.ok(review.some(r => r.field === 'image' && r.value === 'nginx:2'))
  assert.ok(review.some(r => r.field === 'port' && r.value === '0.0.0.0:8080 → 80/tcp' && r.attention))
  assert.ok(review.some(r => r.field === 'environment'))
  assert.doesNotMatch(JSON.stringify(review), /TOKEN_EXAMPLE|secret-before|secret-next|NAME/)
  assert.equal(b.services.web.environment.TOKEN_EXAMPLE, 'secret-next-$$NAME-$${NAME}-$$$$')
})
