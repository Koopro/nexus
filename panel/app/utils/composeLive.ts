import { readVisual } from './composeVisual.ts'

type Fields = { image: string[] | null; ports: string[] | null; volumes: string[] | null }
type SavedPlan = Record<string, Fields>
type Binding = { host_ip: string; published: number; target: number; protocol: 'tcp' | 'udp' }
type Volume = { name: string; target: string; read_only: boolean }
type Service =
  | { state: 'running'; image: string | null; ports: Binding[] | null; volumes: Volume[] | null }
  | { state: 'not_running' | 'unknown' }
export type RuntimeSnapshot = { project: string; services: Record<string, Service> | null }
type FieldName = keyof Fields
type FieldChange = { name: FieldName; saved: string[]; observed: string[] | null }
type Row = {
  service: string
  state: 'matches' | 'changed' | 'uncertain' | 'notRunning' | 'notObserved' | 'extra'
  fields: FieldChange[]
}

const projectKey = /^[a-z0-9][a-z0-9_-]{0,62}$/
const reference = /^(?:(?:[a-z0-9][a-z0-9.-]*)(?::[0-9]{1,5})?\/)?(?:[a-z0-9]+(?:[._-]+[a-z0-9]+)*\/)*[a-z0-9]+(?:[._-]+[a-z0-9]+)*(?::[A-Za-z0-9_][A-Za-z0-9_.-]{0,127})?(?:@sha256:[0-9a-f]{64})?$/
const mountTarget = /^\/(?:[A-Za-z0-9._-]+\/)*[A-Za-z0-9._-]+$/
const portRange = (v: number) => Number.isInteger(v) && v > 0 && v <= 65535
const sorted = (v: string[]) => [...new Set(v)].sort()
const renderPort = (p: Binding) => {
  const ip = p.host_ip.includes(':') ? `[${p.host_ip}]` : p.host_ip
  return `${ip}:${p.published} → ${p.target}/${p.protocol}`
}
const renderVolume = (v: Volume) => `${v.name} → ${v.target}${v.read_only ? ' (ro)' : ''}`

/** An allowlist projection. Runtime comparison never consumes the normal editor's .env content. */
export function livePlan(project: string, compose: string, hasEnv: boolean): SavedPlan | null {
  if (hasEnv || !projectKey.test(project)) return null
  const saved = readVisual(compose, '', true)
  if (!saved) return null
  return Object.fromEntries(Object.entries(saved.services).map(([name, service]) => [name, {
    image: [service.image],
    ports: sorted((service.ports ?? []).map(p => renderPort({ ...p, published: Number(p.published) }))),
    // This is the documented Compose default for the precisely recognized visual form:
    // top-level volume keys have empty definitions and cannot override their engine name.
    volumes: sorted((service.volumes ?? []).map(v => renderVolume({ ...v, name: `${project}_${v.source}` }))),
  }]))
}

function runtimeFields(project: string, service: Extract<Service, { state: 'running' }>): Fields {
  const { image, ports, volumes } = service
  return {
    image: typeof image === 'string' && image.length <= 255 && reference.test(image)
      && !image.startsWith('sha256:') && !/^[a-f0-9]{12,}$/i.test(image) ? [image] : null,
    ports: Array.isArray(ports) && ports.length <= 16 && ports.every(p => p &&
      typeof p.host_ip === 'string' && p.host_ip.length <= 45 && /^[.:\da-f]+$/i.test(p.host_ip)
      && portRange(p.published) && portRange(p.target) && ['tcp', 'udp'].includes(p.protocol))
      ? sorted(ports.map(renderPort)) : null,
    volumes: Array.isArray(volumes) && volumes.length <= 16 && volumes.every(v => v
      && typeof v.name === 'string' && v.name.startsWith(project + '_')
      && projectKey.test(v.name.slice(project.length + 1))
      && typeof v.target === 'string' && v.target.length <= 255 && mountTarget.test(v.target)
      && !v.target.split('/').some(s => s === '.' || s === '..') && typeof v.read_only === 'boolean')
      ? sorted(volumes.map(renderVolume)) : null,
  }
}

/** Textual comparisons only: same tag does not prove that the loaded image bytes match. */
export function liveComparison(project: string, plan: SavedPlan, snapshot: RuntimeSnapshot): Row[] | null {
  if (snapshot?.project !== project || !snapshot.services || typeof snapshot.services !== 'object'
    || Array.isArray(snapshot.services)) return null
  const { services } = snapshot
  const names = Object.keys(services)
  if (names.length > 32 || names.some(n => !projectKey.test(n))) return null
  const result: Row[] = []
  for (const name of [...new Set([...Object.keys(plan), ...names])].sort()) {
    const expected = Object.hasOwn(plan, name) ? plan[name] : undefined
    const observed = Object.hasOwn(services, name) ? services[name] : undefined
    if (!expected && observed?.state === 'not_running') continue
    if (!expected && observed?.state === 'running') {
      result.push({ service: name, state: 'extra', fields: [] })
    } else if (expected && !Object.hasOwn(services, name)) {
      result.push({ service: name, state: 'notObserved', fields: [] })
    } else if (expected && observed?.state === 'not_running') {
      result.push({ service: name, state: 'notRunning', fields: [] })
    } else if (!expected || observed?.state !== 'running') {
      result.push({ service: name, state: 'uncertain', fields: [] })
    } else {
      const current = runtimeFields(project, observed)
      const names = ['image', 'ports', 'volumes'] as const
      const fields: FieldChange[] = []
      for (const field of names) {
        const saved = expected[field] ?? []
        const value = current[field]
        if (value === null || JSON.stringify(saved) !== JSON.stringify(value)) {
          fields.push({ name: field, saved, observed: value })
        }
      }
      result.push({
        service: name,
        state: fields.some(f => f.observed === null) ? 'uncertain' : fields.length ? 'changed' : 'matches',
        fields,
      })
    }
  }
  return result
}
