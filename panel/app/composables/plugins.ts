/** Plugins (agent: /api/v1/plugins). Each machine keeps its own packages and connections. */
import type { NodeEntry } from './types'

/** A package label: one string, or one per language. */
export type PText = string | Record<string, string> | null | undefined

export type Risk = 'change' | 'admin'

export interface PAction {
  label: PText
  risk: Risk
  package_risk: Risk
  confirm: PText
  icon: string
  inputs: Record<string, { kind: 'id' | 'entity_id' | 'number' | 'bool' | 'text'; label: PText; min: number | null; max: number | null }>
  method: string
  path: string
  enabled: boolean
}

export interface PPackage {
  id: string
  name: string
  version: string
  description: PText
  author: string
  homepage: string
  icon: string
  auth: { label: PText; help: PText; header: string }
  default_port: number | null
  pages: { id: string; title: PText }[]
  actions: Record<string, PAction>
  forms: Record<string, { title: PText; load: string; save: string; fields: number; enabled: boolean }>
  source: 'official' | 'file'
  sha256: string
  installed?: number
  disabled?: string[]
  admin_only?: string[]
  update?: string | null
  broken?: boolean
  /** Only in a review. */
  installed_version?: string | null
  new_rights?: string[]
}

export interface PConnection {
  id: string
  package: string
  name: string
  url: string
  address: string | null
  lan: boolean
  allow_http: boolean
  readonly: boolean
  created: number
  has_secret: boolean
}

export interface PCatalogEntry {
  id: string
  name: string
  version: string
  description: PText
  icon: string
  sha256?: string
}

/** Official packages of the latest release, with the signature the installing machine checks. */
export interface PSigned {
  packages: PCatalogEntry[]
  signed: Record<string, string>
}

/** What a review and an install send: an official id (with the signed list) or a file's text. */
export type PSource = {
  official?: string
  text?: string
  signed?: Record<string, string>
}

export interface POverview {
  packages: PPackage[]
  connections: PConnection[]
  catalog: PCatalogEntry[]
}

export interface PCell {
  value: string | number | boolean | null
  warn: boolean
}

export type PBlock =
  | { type: 'stats'; title: PText; items: { label: PText; value: PCell['value']; format: string; warn: boolean }[] }
  | { type: 'table'; title: PText; empty: PText; columns: { label: PText; format: string }[]; rows: { cells: PCell[]; actions: { action: string; params: Record<string, unknown> }[] }[] }
  | { type: 'counts'; title: PText; total: { label: PText; count: number }; groups: { label: PText; count: number }[] }
  | { type: 'log'; title: PText; text: string }
  | { type: 'buttons'; actions: string[] }
  | { type: 'form'; form: string; title: PText }
  | { type: 'error'; error: string }

/** The label in the panel's language, else English, else any. */
export function ptext(t: PText): string {
  if (!t) return ''
  if (typeof t === 'string') return t
  const lang = intlLocale().slice(0, 2)
  return t[lang] ?? t.en ?? Object.values(t)[0] ?? ''
}

// Icons have to be in the panel's bundle (nuxt.config.ts); anything else shows a puzzle piece.
const ICONS = new Set(['clapperboard', 'house', 'refresh-cw', 'play', 'square', 'message-square', 'rotate-ccw', 'power', 'lightbulb', 'thermometer', 'blinds', 'sparkles', 'scroll-text', 'archive', 'arrow-up-circle', 'toggle-right', 'tv', 'images', 'file-text', 'film', 'music', 'book-open', 'download', 'shield', 'globe', 'database'])
export function picon(name: string | undefined, fallback = 'puzzle'): string {
  return `i-lucide-${name && ICONS.has(name) ? name : fallback}`
}

/** Formats a value a package reported. */
export function pformat(v: PCell['value'], format: string): string {
  if (v === null || v === undefined || v === '') return '–'
  switch (format) {
    case 'bool':
      return v ? tr('plugins.yes') : tr('plugins.no')
    case 'number':
      return typeof v === 'number' ? v.toLocaleString(intlLocale()) : String(v)
    case 'bytes':
      return typeof v === 'number' ? formatBytes(v) : String(v)
    case 'datetime': {
      const d = new Date(String(v))
      return Number.isNaN(d.getTime()) ? String(v) : d.toLocaleString(intlLocale(), { dateStyle: 'medium', timeStyle: 'short' })
    }
    default:
      return String(v)
  }
}

export const pluginPath = (node: string, rest = '') => nodePath(node, `plugins${rest ? `/${rest}` : ''}`)

/** Route of an action: admin actions go where only admins are let through. */
export const actionPath = (node: string, conn: string, id: string, risk: Risk) =>
  pluginPath(node, `connections/${encodeURIComponent(conn)}/${risk === 'admin' ? 'admin' : 'run'}/${encodeURIComponent(id)}`)

/** Every machine's plugins, polled together. */
export function usePlugins(ms = 30000) {
  const { nodes, refresh: refreshNodes } = useNodes()
  const poll = usePolling(async () => {
    if (!nodes.value.length) await refreshNodes()
    return Promise.all(
      nodes.value.map(async (node: NodeEntry) => {
        try {
          return { node, data: await api<POverview>(pluginPath(node.id)), error: null as string | null }
        } catch (e) {
          return { node, data: null, error: apiError(e) }
        }
      }),
    )
  }, ms)
  return { ...poll, nodes }
}

/** The few values a package names for start page tiles and alerts. */
export interface PSummary {
  id: string
  name: string
  package: string
  icon: string
  error: string | null
  items: { label: PText; value: PCell['value']; format: string; alert: boolean | null; message: PText }[]
}

/** Shared by all plugin tiles: one request per machine and minute, only while a tile shows it. */
const summaryTimers = new Map<string, { users: number; timer: ReturnType<typeof setInterval> }>()
export function usePluginSummaries() {
  const summaries = useState<Record<string, { list: PSummary[] | null; error: string | null }>>('plugin-summaries', () => ({}))
  async function load(node: string) {
    let next: { list: PSummary[] | null; error: string | null }
    try {
      next = { list: await api<PSummary[]>(pluginPath(node, 'summary')), error: null }
    } catch (e) {
      next = { list: null, error: apiError(e) }
    }
    summaries.value = { ...summaries.value, [node]: next }
  }
  function start(node: string) {
    const shared = summaryTimers.get(node)
    if (shared) {
      shared.users++
      return
    }
    void load(node)
    summaryTimers.set(node, { users: 1, timer: setInterval(() => document.visibilityState === 'visible' && load(node), 60000) })
  }
  function stop(node: string) {
    const shared = summaryTimers.get(node)
    if (!shared || --shared.users > 0) return
    clearInterval(shared.timer)
    summaryTimers.delete(node)
  }
  /** Keeps a machine's summary fresh while the calling component is on the page. */
  function watchNode(node: () => string) {
    let current = ''
    onMounted(() => start((current = node())))
    watch(node, (n) => {
      stop(current)
      start((current = n))
    })
    onBeforeUnmount(() => stop(current))
  }
  return { summaries, watchNode }
}
