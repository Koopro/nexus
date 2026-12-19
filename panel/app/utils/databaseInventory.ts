import type { Container } from '../composables/types'
import type { DatabaseEngine } from './databaseTemplates'

/** Only the two official image repositories, including explicit Docker Hub references. */
export function databaseEngine(image: string): DatabaseEngine | null {
  const repository = image.split('@', 1)[0]?.replace(/:[^/:]+$/, '').replace(/^(?:(?:docker\.io|index\.docker\.io|registry-1\.docker\.io)\/)?(?:library\/)?/, '')
  return repository === 'postgres' ? 'postgresql' : repository === 'mongo' ? 'mongodb' : null
}

type DatabaseState = 'unknown' | 'paused' | 'starting' | 'unhealthy' | 'stopped' | 'running'
type DockerState = Pick<Container, 'state' | 'status'>

export function databaseState(c: DockerState, reachable: boolean): DatabaseState {
  if (!reachable) return 'unknown'
  if (c.state === 'paused') return 'paused'
  if (c.state === 'restarting') return 'starting'
  const exit = /^Exited \((\d+)\)/.exec(c.status)?.[1]
  if (c.state === 'dead' || (exit && !['0', '137', '143'].includes(exit))) return 'unhealthy'
  if (c.state !== 'running') return 'stopped'
  if (/\(unhealthy\)/i.test(c.status)) return 'unhealthy'
  if (/\(health: starting\)/i.test(c.status)) return 'starting'
  return 'running'
}

/** Only trusted route segments, also when a node reports a malformed Docker label. */
export function databaseLinks(node: string, c: Pick<Container, 'id' | 'compose_project'>) {
  if (!/^[a-zA-Z0-9_-]+$/.test(node) || !/^[a-f0-9]{12,64}$/.test(c.id)) return null
  const root = `/nodes/${encodeURIComponent(node)}`
  return {
    container: `${root}/containers/${encodeURIComponent(c.id)}`,
    stack: c.compose_project && /^[a-z0-9][a-z0-9_-]*$/.test(c.compose_project) ? `${root}/stacks/${c.compose_project}` : null,
  }
}
