import type { Container } from '~/composables/types'
import type { BackupPlanConfig } from '~/composables/useBackups'

export type ServiceTarget = { kind: 'service'; node: string; id: string }
export type PassportTarget = ServiceTarget | { kind: 'machine'; id: string } | { kind: 'monitor'; id: string }
export interface Passport {
  revision: string
  note: string
  depends_on: PassportTarget[]
}
export interface PassportView {
  passport: Passport | null
  used_by: ServiceTarget[]
  more_used_by: boolean
}

const valid = (s?: string | null) => !!s && /^[a-z\d][a-z\d._-]{0,79}$/i.test(s)

/** Compose identity is stable across normal redeploys; standalone uses the full Docker ID. */
export function serviceKey(id: string, project?: string | null, service?: string | null) {
  if (valid(project) && valid(service)) return `compose:${project}:${service}`
  return /^[\da-f]{64}$/i.test(id) ? `container:${id}` : null
}

export function linkKey(ref: PassportTarget): string {
  return ref.kind === 'service' ? `${ref.kind}:${ref.node}:${ref.id}` : `${ref.kind}:${ref.id}`
}

/** State of a group of Compose replicas, not a diagnosis of the application. */
export function serviceState(containers: Container[]) {
  if (!containers.length) return 'unknown'
  const running = containers.filter(c => c.state === 'running' && !/\((?:unhealthy|health: starting)\)/.test(c.status)).length
  if (running) return running === containers.length ? 'running' : 'partial'
  if (containers.every(c => c.state === 'exited' || c.state === 'dead')) return 'stopped'
  if (containers.every(c => c.state === 'running' && /\(unhealthy\)/.test(c.status))) return 'unhealthy'
  return 'unknown'
}

/** A config/stack/path backup is never counted as named-volume protection. */
export function volumePlans<T extends Pick<BackupPlanConfig, 'node' | 'items'>>(plans: T[], machine: string, volume: string): T[] {
  return plans.filter(p => p.node === machine && p.items.some(i => i.kind === 'volume' && i.name === volume))
}
