/** A deliberately bounded Compose subset. JSON is valid YAML; using JSON here allows
 * lossless validation/review of documents this form produces without a second YAML parser.
 * Compose still performs its existing validation on the target before anything is saved. */
export type VisualService = {
  name: string
  image: string
  env: string
  ports: { host: string; target: string; protocol: 'tcp' | 'udp'; all: boolean }[]
  mounts: { name: string; target: string; readonly: boolean }[]
  networks: string
}

export const visualLimits = { services: 8, ports: 6, mounts: 6 } as const
const key = /^[a-z0-9][a-z0-9_-]{0,62}$/
const envKey = /^[A-Za-z_][A-Za-z0-9_]{0,79}$/
const targetPath = /^\/(?:[A-Za-z0-9._-]+\/)*[A-Za-z0-9._-]+$/
const image = /^(?:(?:[a-z0-9][a-z0-9.-]*)(?::[0-9]{1,5})?\/)?(?:[a-z0-9]+(?:[._-]+[a-z0-9]+)*\/)*[a-z0-9]+(?:[._-]+[a-z0-9]+)*(?::[A-Za-z0-9_][A-Za-z0-9_.-]{0,127})?(?:@sha256:[0-9a-f]{64})?$/
const numericPort = /^[1-9][0-9]{0,4}$/

export function newVisualService(name = ''): VisualService {
  return { name, image: '', env: '', ports: [], mounts: [], networks: '' }
}

type Port = { target: number; published: string; host_ip: '127.0.0.1' | '0.0.0.0'; protocol: 'tcp' | 'udp' }
type Mount = { type: 'volume'; source: string; target: string; read_only: boolean }
type Service = {
  image: string
  security_opt: ['no-new-privileges:true']
  environment?: Record<string, string>
  ports?: Port[]
  volumes?: Mount[]
  networks?: string[]
}
type Model = { services: Record<string, Service>; volumes?: Record<string, object>; networks?: Record<string, object> }
type Issue = { row: number; field: 'name' | 'image' | 'environment' | 'port' | 'mount' | 'network' }

export function buildVisual(services: VisualService[]): { text: string; issues: Issue[] } {
  const issues: Issue[] = []
  const model: Model = { services: Object.create(null) }
  const names = new Set<string>()
  const usedPorts = new Set<string>()
  if (services.length < 1 || services.length > visualLimits.services) return { text: '', issues: [] }
  services.forEach((s, row) => {
    const issue = (field: Issue['field']) => {
      if (!issues.some(x => x.row === row && x.field === field)) issues.push({ row, field })
    }
    const name = s.name.trim()
    if (!key.test(name) || names.has(name)) issue('name')
    names.add(name)
    const source = s.image.trim()
    if (source.length > 255 || !image.test(source)) issue('image')
    const entry: Service = { image: source, security_opt: ['no-new-privileges:true'] }
    const env: Record<string, string> = Object.create(null)
    if (s.env.length > 4096) issue('environment')
    for (const line of s.env.slice(0, 4096).split(/\r?\n/)) {
      if (!line.trim()) continue
      const sep = line.indexOf('=')
      const name = line.slice(0, sep)
      const value = line.slice(sep + 1)
      if (sep < 1 || !envKey.test(name) || /[\u0000-\u001f\u007f]/.test(value) || Object.hasOwn(env, name)) {
        issue('environment')
      } else {
        // Keep values literal through Compose interpolation (including ${...} text).
        env[name] = value.replaceAll('$', () => '$$')
      }
    }
    if (Object.keys(env).length) entry.environment = env

    if (s.ports.length > visualLimits.ports) issue('port')
    const ports: Port[] = []
    for (const p of s.ports) {
      const pair = `${p.protocol}/${p.host}`
      if (!numericPort.test(p.host) || Number(p.host) > 65535 || !numericPort.test(p.target)
        || Number(p.target) > 65535 || !['tcp', 'udp'].includes(p.protocol) || usedPorts.has(pair)) {
        issue('port')
        continue
      }
      usedPorts.add(pair)
      ports.push({ target: Number(p.target), published: p.host, host_ip: p.all ? '0.0.0.0' : '127.0.0.1', protocol: p.protocol })
    }
    if (ports.length) entry.ports = ports

    if (s.mounts.length > visualLimits.mounts) issue('mount')
    const mounts: Mount[] = []
    const usedTargets = new Set<string>()
    for (const v of s.mounts) {
      if (!key.test(v.name) || v.target.length > 255 || !targetPath.test(v.target)
        || v.target.split('/').some(x => x === '.' || x === '..') || usedTargets.has(v.target)) {
        issue('mount')
        continue
      }
      usedTargets.add(v.target)
      mounts.push({ type: 'volume', source: v.name, target: v.target, read_only: v.readonly })
      model.volumes ??= Object.create(null) as Record<string, object>
      model.volumes[v.name] = {}
    }
    if (mounts.length) entry.volumes = mounts

    const networks = s.networks.split(/[ ,]+/).filter(Boolean)
    if (networks.length > 4 || networks.some(n => !key.test(n) || n === 'default') || new Set(networks).size !== networks.length) {
      issue('network')
    } else if (networks.length) {
      entry.networks = networks
      model.networks ??= Object.create(null) as Record<string, object>
      for (const network of networks) model.networks[network] = {}
    }
    model.services[name] = entry
  })
  return { text: issues.length ? '' : JSON.stringify(model, null, 2) + '\n', issues }
}

function keysOf(o: unknown): string[] {
  return o !== null && typeof o === 'object' && !Array.isArray(o) ? Object.keys(o) : []
}

/** Rebuild and compare the entire normalized serialization. Anything we cannot faithfully
 * round trip stays in manual YAML, including extra keys, duplicate JSON names, interpolation
 * in model fields, extensions, host mounts, privilege, includes and arbitrary YAML. */
export function readVisual(text: string, env: string, excludeEnvironment = false): Model | null {
  if (env.trim() || text.length > 120_000) return null
  try {
    const parsed: Model = JSON.parse(text)
    const services: VisualService[] = keysOf(parsed.services).map(name => {
      const s = parsed.services[name]!
      // Live comparison doesn't need environment names or values; stop before
      // the normal configuration-review path reads or reserializes them.
      if (excludeEnvironment && Object.hasOwn(s, 'environment')) throw Error()
      return {
        name, image: s.image,
        env: keysOf(s.environment).map(name => {
          const value = s.environment![name]!
          if (typeof value !== 'string') throw Error()
          return name + '=' + value.replaceAll('$$', () => '$')
        }).join('\n'),
        ports: (s.ports ?? []).map(p => ({ host: p.published, target: String(p.target), protocol: p.protocol, all: p.host_ip === '0.0.0.0' })),
        mounts: (s.volumes ?? []).map(v => ({ name: v.source, target: v.target, readonly: v.read_only })),
        networks: (s.networks ?? []).join(' '),
      }
    })
    return buildVisual(services).text.trim() === text.trim() && text.trim() ? parsed : null
  } catch {
    return null
  }
}

export type ReviewChange = { service: string; field: 'service' | 'image' | 'port' | 'mount' | 'network' | 'environment'; action: 'added' | 'removed' | 'changed'; value?: string; previous?: string; attention?: boolean }

export function reviewVisual(before: Model | null, after: Model): ReviewChange[] {
  const result: ReviewChange[] = []
  const a = before?.services ?? {}
  const b = after.services
  for (const service of new Set([...Object.keys(a), ...Object.keys(b)])) {
    const old = Object.hasOwn(a, service) ? a[service] : undefined
    const next = Object.hasOwn(b, service) ? b[service] : undefined
    if (!old || !next) result.push({ service, field: 'service', action: next ? 'added' : 'removed', attention: !next })
    if (old?.image !== next?.image) {
      result.push({ service, field: 'image', action: old ? next ? 'changed' : 'removed' : 'added', value: next?.image ?? old?.image, previous: old && next ? old.image : undefined })
    }
    const list = (field: 'port' | 'mount' | 'network', oldList: string[], newList: string[], attention = false) => {
      for (const item of oldList) if (!newList.includes(item)) result.push({ service, field, action: 'removed', value: item, attention })
      for (const item of newList) if (!oldList.includes(item)) result.push({ service, field, action: 'added', value: item, attention })
    }
    const ports = (s?: Service) => (s?.ports ?? []).map(p => `${p.host_ip}:${p.published} → ${p.target}/${p.protocol}`)
    const mounts = (s?: Service) => (s?.volumes ?? []).map(v => `${v.source} → ${v.target}${v.read_only ? ' (ro)' : ''}`)
    list('port', ports(old), ports(next), true)
    list('mount', mounts(old), mounts(next), true)
    list('network', old?.networks ?? [], next?.networks ?? [])
    if (JSON.stringify(old?.environment) !== JSON.stringify(next?.environment)) {
      // Neither values nor keys from the application environment are included.
      result.push({ service, field: 'environment', action: 'changed' })
    }
  }
  return result
}
