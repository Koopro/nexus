/** Scheduled backups: plans, their runs and the archives at the destination. */

export type BackupItem =
  | { kind: 'volume'; name: string }
  | { kind: 'stack'; name: string }
  | { kind: 'path'; path: string }
  | { kind: 'nexus' }

export type DestinationType = 'local' | 'smb' | 'nfs' | 'sftp'
export interface Destination {
  type: DestinationType
  path?: string
  host?: string
  share?: string
  username?: string
  password?: string
  domain?: string
  version?: string
  export?: string
  options?: string
  port?: number
  private_key?: string
  host_key?: string
}

export interface BackupSchedule {
  mode: 'off' | 'hours' | 'daily' | 'weekly'
  every_hours: number
  time: string
  days: number[]
  tz: string
}

export interface BackupRun {
  started: number
  finished: number
  ok: boolean
  trigger: 'schedule' | 'manual'
  file: string
  size: number
  error: string
  warnings: string[]
  items: BackupItem[]
}

export interface BackupPlanConfig {
  id?: string
  name: string
  node: string
  items: BackupItem[]
  destination: Destination
  schedule: BackupSchedule
  retention: { keep_last: number; keep_days: number }
  stop_containers: boolean
  /** Empty: readable archives. The hub only sends a placeholder back. */
  passphrase: string
  notifiers: string[]
  notify_success: boolean
  paused: boolean
  max_age_hours: number
}

export interface BackupPlan extends BackupPlanConfig {
  id: string
  prefix: string
  target: string
  next_run: number | null
  running: string | null
  last: BackupRun | null
  last_success: number | null
  coverage_run?: { started: number; finished: number } | null
}

export interface BackupDetail extends BackupPlan {
  restore_drill?: boolean
  history: BackupRun[]
}

export interface BackupArchive {
  name: string
  size: number
  time: number
  items: BackupItem[]
  drill_volumes?: string[]
}

export function backupFreshness(p: BackupPlan, available: boolean, now = Date.now()) {
  if (!p.max_age_hours) return 'off'
  if (!available || p.last_success === undefined) return 'unknown'
  if (p.last_success === null) return 'noSuccess'
  const age = now - p.last_success * 1000
  if (age < 0) return 'unknown'
  return age >= p.max_age_hours * 3600000 ? 'overdue' : 'current'
}

export function useBackupFreshness() {
  const { states } = useFleet()
  return (p: BackupPlan, hubAvailable: boolean) => {
    const node = states.value[p.node]
    return backupFreshness(p, hubAvailable && (p.node === 'local' || !!(node?.system && !node.error)))
  }
}

export function useBackups() {
  const plans = useState<BackupPlan[] | null>('backups', () => null)
  const available = useState('backups-available', () => false)
  const freshness = useBackupFreshness()
  async function refresh() {
    try {
      plans.value = await api<BackupPlan[]>('/api/backups')
      available.value = true
      return plans.value
    } catch (e) {
      available.value = false
      throw e
    }
  }
  const failing = computed(() => (plans.value ?? []).filter((p) => p.last && !p.last.ok).length)
  const attention = computed(() => (plans.value ?? []).filter((p) => {
    const status = freshness(p, available.value)
    return status === 'overdue' || status === 'noSuccess' || status === 'unknown'
  }).length)
  return { plans, refresh, failing, attention, freshness, available }
}

export const isEncrypted = (a: BackupArchive) => a.name.endsWith('.age')

export function itemKey(i: BackupItem): string {
  return i.kind === 'path' ? `path:${i.path}` : i.kind === 'nexus' ? 'nexus' : `${i.kind}:${i.name}`
}

export function itemLabel(i: BackupItem): string {
  switch (i.kind) {
    case 'volume':
    case 'stack':
      return i.name
    case 'path':
      return i.path
    case 'nexus':
      return tr('backups.items.nexus')
  }
}

export function itemIcon(kind: BackupItem['kind']): string {
  return { volume: 'i-lucide-hard-drive', stack: 'i-lucide-layers', path: 'i-lucide-folder', nexus: 'i-lucide-settings' }[kind]
}

export function destIcon(type: DestinationType): string {
  return { local: 'i-lucide-folder', smb: 'i-lucide-server', nfs: 'i-lucide-server', sftp: 'i-lucide-key-round' }[type]
}

/** "ok", "error" or "idle" for a plan's last run. */
export function planTone(p: BackupPlan): 'ok' | 'error' | 'idle' | 'loading' {
  if (p.running) return 'loading'
  if (!p.last) return 'idle'
  return p.last.ok ? 'ok' : 'error'
}

/** "in 3 h", "tomorrow 03:00" style text for the next run. */
export function nextRunText(t: number | null): string {
  if (t == null) return tr('backups.manualOnly')
  const d = new Date(t * 1000)
  const now = new Date()
  const time = d.toLocaleTimeString(intlLocale(), { hour: '2-digit', minute: '2-digit' })
  const days = Math.round((new Date(d).setHours(0, 0, 0, 0) - new Date(now).setHours(0, 0, 0, 0)) / 86400000)
  if (t * 1000 <= Date.now()) return tr('backups.dueNow')
  if (days === 0) return tr('backups.todayAt', { time })
  if (days === 1) return tr('backups.tomorrowAt', { time })
  return d.toLocaleString(intlLocale(), { weekday: 'short', day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' })
}

export function dateTime(t: number): string {
  return new Date(t * 1000).toLocaleString(intlLocale(), { dateStyle: 'medium', timeStyle: 'short' })
}
