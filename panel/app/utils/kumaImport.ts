/**
 * Reads what Uptime Kuma gives out: the JSON backup of version 1 (Settings, Backup) or the text of
 * its /metrics page, which versions 1 and 2 have. Everything stays in the browser until the person
 * picks what to add. Logins, headers and notification settings are never taken over.
 */
export type KumaSkip = 'type' | 'cron' | 'upside' | 'login' | 'target'
export interface KumaRow {
  name: string
  kind: string
  target: string
  /** Body for `POST /api/monitors`, without notifiers; null when it can't be taken over. */
  monitor: Record<string, unknown> | null
  skip?: KumaSkip
}
export const KUMA_LIMIT = 200

type Raw = Record<string, unknown>
const text = (v: unknown) => (typeof v === 'string' && v !== 'null' ? v.trim() : '')
const number = (v: unknown, fallback: number, min: number, max: number) => {
  const n = v === null || v === '' ? NaN : Number(v)
  return Number.isFinite(n) ? Math.min(max, Math.max(min, Math.round(n))) : fallback
}
const HOST = /^[a-z0-9._:][a-z0-9._:-]{0,252}$/i

function webAddress(raw: string) {
  try {
    const u = new URL(raw)
    return ['http:', 'https:'].includes(u.protocol) && u.hostname && !u.username && !u.password ? raw : ''
  } catch {
    return ''
  }
}

function convert(m: Raw): KumaRow | null {
  const kind = text(m.type)
  // Groups only sort Kuma's list.
  if (!kind || kind === 'group') return null
  const url = text(m.url)
  const host = text(m.hostname)
  const container = text(m.docker_container).replace(/^\//, '')
  const web = kind === 'http' || kind === 'keyword'
  const target = web ? url : kind === 'docker' ? container : kind === 'port' ? `${host}:${text(m.port) || m.port || ''}` : host || url
  const row: KumaRow = { name: (text(m.name) || target || kind).slice(0, 100), kind, target: target.replace(/\/\/[^/@]*@/, '//').slice(0, 200), monitor: null }
  const skip = (why: KumaSkip) => ({ ...row, skip: why })
  if (kind === 'push') return skip('cron')
  if (m.upsideDown === true || m.upsideDown === 1) return skip('upside')
  const common = {
    name: row.name,
    interval: number(m.interval, 60, 20, 86_400),
    timeout: number(m.timeout, 10, 1, 60),
    retries: number(m.maxretries, 1, 0, 10),
    paused: m.active === false || m.active === 0,
  }
  if (web) {
    if (!webAddress(url)) return skip('target')
    const method = (text(m.method) || 'GET').toUpperCase()
    if (text(m.authMethod) || text(m.basic_auth_user) || text(m.headers) || text(m.body)) return skip('login')
    const codes = Array.isArray(m.accepted_statuscodes) ? m.accepted_statuscodes.filter((c) => /^\d{3}(-\d{3})?$/.test(String(c))).join(',') : ''
    const keyword = kind === 'keyword' ? text(m.keyword) : ''
    // The metrics page names the type but not the word, and a check without it would say less.
    if (kind === 'keyword' && !keyword) return skip('target')
    row.monitor = {
      ...common, type: 'http', url, method, keyword,
      invert_keyword: keyword ? m.invertKeyword === true : false,
      accepted_status: codes || '200-299',
      ignore_tls: m.ignoreTls === true,
      cert_expiry_days: m.expiryNotification === false || !url.startsWith('https:') ? 0 : 14,
    }
  } else if (kind === 'port' || kind === 'ping') {
    const port = number(m.port, 0, 0, 65_535)
    if (!HOST.test(host) || (kind === 'port' && !port)) return skip('target')
    row.monitor = kind === 'port' ? { ...common, type: 'tcp', host, port } : { ...common, type: 'ping', host }
  } else if (kind === 'dns') {
    if (!HOST.test(host)) return skip('target')
    // Kuma may list several resolvers; one is enough here.
    row.monitor = { ...common, type: 'dns', host, record_type: text(m.dns_resolve_type) || 'A', server: text(m.dns_resolve_server).split(',')[0]!.trim(), expect: '' }
  } else if (kind === 'docker') {
    if (!/^[\w.-]+$/.test(container)) return skip('target')
    row.monitor = { ...common, type: 'docker', node: 'local', container }
  } else return skip('type')
  return row
}

/** The labels of one line like `monitor_status{monitor_name="A \"b\"",monitor_type="http"} 1`. */
function labels(line: string): Raw {
  const out: Raw = {}
  for (const [, key, value] of line.matchAll(/monitor_(\w+)="((?:[^"\\]|\\.)*)"/g)) out[key!] = value!.replace(/\\(.)/g, (_, c) => (c === 'n' ? ' ' : c))
  return out
}

/** Every monitor in it, or null when the text is neither a Kuma backup nor its metrics. */
export function readKuma(source: string): KumaRow[] | null {
  let list: Raw[]
  if (/^\s*[[{]/.test(source)) {
    try {
      const data = JSON.parse(source) as Raw
      if (!Array.isArray(data?.monitorList)) return null
      list = data.monitorList.filter((m): m is Raw => !!m && typeof m === 'object')
    } catch {
      return null
    }
  } else {
    list = source.split('\n').filter((l) => l.startsWith('monitor_status{')).map(labels)
    if (!list.length) return null
  }
  return list.slice(0, KUMA_LIMIT).flatMap((m) => convert(m) ?? [])
}

/** What a monitor checks, to notice ones that are already there. */
export function checkKey(m: Raw): string {
  return JSON.stringify([m.type, m.url || null, m.host || null, m.type === 'tcp' ? m.port : null, m.type === 'dns' ? m.record_type : null, m.container || null, m.keyword || null])
}
