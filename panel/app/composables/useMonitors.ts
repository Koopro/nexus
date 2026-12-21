/** Uptime monitoring: monitors, notification channels, maintenance windows and status pages. */

export type MonitorType = 'http' | 'tcp' | 'ping' | 'dns' | 'docker'
export type MonitorStatus = 'up' | 'down' | 'pending' | 'maintenance' | 'paused' | 'unknown'
/** [unix time, 0 down | 1 up | 2 pending | 3 maintenance, ms] */
export type Beat = [number, number, number]

export interface MonitorConfig {
  id?: string
  name: string
  type: MonitorType
  interval: number
  timeout: number
  retries: number
  paused?: boolean
  notifiers: string[]
  // http
  url?: string
  method?: string
  keyword?: string
  invert_keyword?: boolean
  accepted_status?: string
  ignore_tls?: boolean
  cert_expiry_days?: number
  // tcp, ping, dns
  host?: string
  port?: number
  record_type?: string
  server?: string
  expect?: string
  // docker
  node?: string
  container?: string
}

export interface Monitor extends MonitorConfig {
  id: string
  kind: string
  target: string
  status: MonitorStatus
  message: string
  last_check: number | null
  ms: number | null
  uptime_24h: number | null
  uptime_30d: number | null
  avg_ms_24h: number | null
  cert_days: number | null
  down_since: number | null
  maintenance: { title: string; ends_at: number | null; notify_only?: boolean }[]
  beats: Beat[]
}

export interface MonitorDetail extends Monitor {
  jellyfin_playback?: boolean
  uptime_7d?: number | null
  avg_ms_7d?: number | null
  events?: { time: number; status: 'up' | 'down'; message: string }[]
}

export type NotifierType = 'ntfy' | 'discord' | 'telegram' | 'gotify' | 'email' | 'webhook'
export interface Notifier {
  id?: string
  name: string
  type: NotifierType
  default_on: boolean
  last_error?: { time: number; message: string }
  [field: string]: unknown
}

export type Schedule =
  | { type: 'once'; start: number; end: number }
  | { type: 'weekly'; days: number[]; start_minute: number; duration: number; utc_offset: number }
export interface Maintenance {
  id?: string
  title: string
  monitors: string[]
  schedule: Schedule
  enabled: boolean
  active?: boolean
  ends_at?: number | null
  notify_only?: boolean
}

export interface StatusPage {
  id: string
  title: string
  description: string
  monitors: string[]
}

/** Shared monitor list, refreshed by whoever shows it (sidebar badge, monitor pages). */
export function useMonitors() {
  const monitors = useState<Monitor[] | null>('monitors', () => null)
  async function refresh() {
    monitors.value = await api<Monitor[]>('/api/monitors')
    return monitors.value
  }
  const down = computed(() => (monitors.value ?? []).filter((m) => m.status === 'down').length)
  return { monitors, refresh, down }
}

export const SECRET_MASK = '••••••••'

export function statusTone(s: MonitorStatus | string): 'ok' | 'warning' | 'error' | 'idle' | 'loading' {
  switch (s) {
    case 'up':
      return 'ok'
    case 'down':
      return 'error'
    case 'pending':
      return 'warning'
    case 'maintenance':
    case 'paused':
      return 'idle'
    default:
      return 'loading'
  }
}

/** Tailwind class for one uptime bar. */
export function beatClass(s: number | string): string {
  switch (s) {
    case 1:
    case 'up':
      return 'bg-emerald-500'
    case 0:
    case 'down':
      return 'bg-red-500'
    case 2:
    case 'pending':
      return 'bg-amber-500'
    case 3:
    case 'maintenance':
      return 'bg-sky-500'
    default:
      return 'bg-zinc-200 dark:bg-zinc-800'
  }
}

export function formatMs(ms: number | null | undefined): string {
  if (ms == null) return '–'
  return ms >= 1000 ? `${formatNumber(ms / 1000, 2)} s` : `${formatNumber(ms)} ms`
}

/** Uptime with two decimals unless it is a round 100 or 0. */
export function formatUptimePct(p: number | null | undefined): string {
  if (p == null) return '–'
  return formatPercent(p, p === 100 || p === 0 ? 0 : 2)
}

export function typeIcon(type: string): string {
  return (
    {
      http: 'i-lucide-globe',
      keyword: 'i-lucide-text-search',
      tcp: 'i-lucide-plug',
      ping: 'i-lucide-radar',
      dns: 'i-lucide-signpost',
      docker: 'i-lucide-container',
    } as Record<string, string>
  )[type] ?? 'i-lucide-activity'
}

/** What a monitor checks, for display. The hub names containers by machine id; show the machine's name. */
export function monitorTarget(m: Monitor): string {
  if (m.kind !== 'docker' || !m.container) return m.target
  const { nodes } = useNodes()
  return `${m.container} · ${nodes.value.find((n) => n.id === m.node)?.name ?? m.node}`
}
