/** Device alerts: rules for CPU, memory, disks, temperature, offline machines and containers. */

export type AlertMetric = 'cpu' | 'memory' | 'disk' | 'temperature' | 'offline' | 'container' | 'restarts' | 'newdevice' | 'plugin' | 'health' | 'service'

export interface AlertRule {
  id?: string
  metric: AlertMetric
  threshold: number
  for_secs: number
  machines: string[]
  filter: string
  notifiers: string[]
  enabled: boolean
  repeat_mins: number
}

export interface ActiveAlert {
  rule: string
  metric: AlertMetric
  machine: string
  machine_name: string
  subject: string
  value: number
  since: number
  acknowledgment?: { username: string; at: number; revision: string | null } | null
  message: string
  related_offline_machine?: string
}

export interface AlertEvent {
  time: number
  rule: string
  metric: AlertMetric
  machine: string
  machine_name: string
  subject: string
  firing: boolean
  message: string
}

export interface AlertsOverview {
  rules: AlertRule[]
  active: ActiveAlert[]
  events: AlertEvent[]
  interval: number
}

export const ALERT_METRICS: AlertMetric[] = ['cpu', 'memory', 'disk', 'temperature', 'offline', 'container', 'health', 'restarts', 'service', 'newdevice', 'plugin']

export function metricIcon(m: AlertMetric): string {
  return {
    cpu: 'i-lucide-cpu',
    memory: 'i-lucide-memory-stick',
    disk: 'i-lucide-hard-drive',
    temperature: 'i-lucide-thermometer',
    offline: 'i-lucide-wifi-off',
    container: 'i-lucide-container',
    restarts: 'i-lucide-rotate-ccw',
    newdevice: 'i-lucide-router',
    plugin: 'i-lucide-puzzle',
    health: 'i-lucide-heart-pulse',
    service: 'i-lucide-cog',
  }[m]
}

export function hasThreshold(m: AlertMetric): boolean {
  return m === 'cpu' || m === 'memory' || m === 'disk' || m === 'temperature'
}

/** Shared state, refreshed by the sidebar badge and the alerts page. */
export function useAlerts() {
  const data = useState<AlertsOverview | null>('alerts', () => null)
  const groupDependencies = useState('alerts-group-dependencies', () => false)
  async function refresh() {
    const group = groupDependencies.value
    const next = await api<AlertsOverview>(group ? '/api/alerts?group_dependencies=true' : '/api/alerts')
    if (group === groupDependencies.value) data.value = next
    return next
  }
  const active = computed(() => data.value?.active.length ?? 0)
  return { data, refresh, active, groupDependencies }
}
