import type { BackupPlan } from '../composables/useBackups'
import type { Monitor } from '../composables/useMonitors'
import type { VolumeRow } from '../composables/docker'
import type { Container } from '../composables/types'

export type UpdateScope =
  | { kind: 'images'; refs: string[] }
  | { kind: 'stack'; name: string }
  | { kind: 'container'; id: string }

export const PREFLIGHT_LIMIT = 40

// Match the agent's image update grouping. Do not equate tags with digests or normalize registries.
export function taggedImage(image: string) {
  return image.includes('@') || image.split('/').at(-1)?.includes(':') ? image : `${image}:latest`
}

export function updateImpact(rows: Container[], scope: UpdateScope) {
  const directly = rows.filter(c => {
    if (scope.kind === 'container') return c.id === scope.id
    if (scope.kind === 'stack') return c.compose_project === scope.name
    return scope.refs.some(image => taggedImage(image) === taggedImage(c.image))
  })
  const stacks = new Set(directly.flatMap(c => c.compose_project ? [c.compose_project] : []))
  const ids = new Set(directly.map(c => c.id))
  const affected = rows.filter(c => ids.has(c.id) || (scope.kind === 'images' && c.compose_project && stacks.has(c.compose_project)))
  return affected.slice(0, PREFLIGHT_LIMIT).map(c => ({
    id: c.id, name: c.name, image: c.image, stack: c.compose_project, running: c.state === 'running',
    direct: ids.has(c.id),
  }))
}

export function checkUpdateCoverage(
  node: string,
  container: Pick<Container, 'id' | 'name'>,
  volumes: VolumeRow[] | null,
  backups: BackupPlan[] | null,
  monitors: Monitor[] | null,
  now = Math.floor(Date.now() / 1000),
) {
  const mounted = volumes?.filter(v => v.containers.includes(container.name)) ?? []
  const storage = mounted.slice(0, 5).map(v => {
    const matches = backups?.filter(p => p.node === node && p.items.some(i => i.kind === 'volume' && i.name === v.name)) ?? []
    const successes = matches.map(p => p.last_success).filter((t): t is number => Number.isSafeInteger(t) && t! > 0 && t! <= now)
    return {
      name: v.name,
      result: backups === null ? 'unavailable' : matches.length === 0 ? 'unlinked' : successes.length === 0 ? 'noSuccess' : 'recorded',
      last: successes.length ? successes.reduce((max, t) => Math.max(max, t), 0) : null,
    }
  })
  const checks = (monitors ?? []).filter(m => m.type === 'docker' && m.node === node && (m.container === container.id || m.container === container.name))
  return {
    volumesAvailable: volumes !== null, storage, hiddenVolumes: Math.max(mounted.length - 5, 0),
    monitorsAvailable: monitors !== null,
    monitors: checks.slice(0, 3).map(m => ({
      name: m.name,
      status: ['up', 'down', 'pending', 'maintenance', 'paused'].includes(m.status) ? m.status : 'unknown',
    })),
    hiddenMonitors: Math.max(checks.length - 3, 0),
  }
}
