/** Home Assistant (agent: /api/v1/homeassistant). Each machine reports the instances it can reach. */
import type { NodeEntry } from './types'

export type HaStatus = 'online' | 'offline' | 'starting' | 'stopped' | 'unauthorized'

export interface HaUpdate {
  entity_id: string
  title: string
  installed: string | null
  latest: string | null
  release_url: string | null
  in_progress: boolean
  backup: boolean
}

export interface HaInstance {
  id: string
  name: string
  source: 'container' | 'supervised' | 'remote'
  url: string
  port: number | null
  container: { id: string; name: string; image: string; state: string; running: boolean } | null
  saved: boolean
  has_token: boolean
  status: HaStatus
  error: string | null
  version: string | null
  latest_version: string | null
  update_available: boolean
  install_type: 'container' | 'supervised' | 'os_or_supervised' | 'container_or_core' | null
  location_name: string | null
  updates: HaUpdate[]
  entity_count: number | null
}

export interface HaFound {
  name: string
  url: string
}

export interface HaOverview {
  instances: HaInstance[]
  found: HaFound[]
  latest_version: string | null
  docker: boolean
}

export interface HaBackup {
  id: string
  name: string
  date: string
  size_bytes: number | null
  locations: string[]
  protected: boolean
  automatic: boolean
}

export interface HaEntity {
  entity_id: string
  domain: string
  name: string
  state: string
  unit: string | null
  device_class: string | null
  last_changed: string
  toggle: boolean
}

export const haPath = (node: string, id: string, rest = '') =>
  nodePath(node, `homeassistant/${encodeURIComponent(id)}${rest ? `/${rest}` : ''}`)

/** Address to open Home Assistant in the browser. A container is reached through its machine's address. */
export function haLink(ha: HaInstance, node: NodeEntry | undefined): string {
  if (ha.port == null) return ha.url
  let host = location.hostname
  if (node && !node.local && node.url) {
    try {
      host = new URL(node.url).hostname
    } catch {
      /* keep the panel's host */
    }
  }
  return `http://${host.includes(':') ? `[${host}]` : host}:${ha.port}`
}

export function haDot(ha: HaInstance): 'ok' | 'warning' | 'error' | 'idle' | 'loading' {
  if (ha.status === 'online') return ha.update_available ? 'warning' : 'ok'
  if (ha.status === 'starting') return 'loading'
  if (ha.status === 'stopped') return 'idle'
  if (ha.status === 'unauthorized') return 'warning'
  return 'error'
}

/** All machines' Home Assistant overviews, polled together. */
export function useHomeAssistant(ms = 15000) {
  const { nodes, refresh: refreshNodes } = useNodes()
  const poll = usePolling(async () => {
    if (!nodes.value.length) await refreshNodes()
    const results = await Promise.all(
      nodes.value.map(async (node) => {
        try {
          return { node, data: await api<HaOverview>(nodePath(node.id, 'homeassistant')), error: null as string | null }
        } catch (e) {
          return { node, data: null, error: apiError(e) }
        }
      }),
    )
    return results
  }, ms)
  return { ...poll, nodes }
}
