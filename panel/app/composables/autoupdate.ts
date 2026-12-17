/** Types and helpers for automatic container updates (agent: manage/autoupdate.rs). */

export type UpdatePolicy = 'off' | 'notify' | 'auto'

export interface AutoUpdateSettings {
  enabled: boolean
  /** 0 = Monday. */
  days: number[]
  /** Minutes after midnight, local to `utc_offset`. */
  minute: number
  utc_offset: number
  default_policy: UpdatePolicy
  cleanup: boolean
  verify_secs: number
  /** `container:<name>` or `stack:<name>` → policy. */
  rules: Record<string, UpdatePolicy>
}

export interface UpdateTarget {
  id: string
  name: string
  image: string
  running: boolean
  stack: string | null
  service: string | null
  policy: UpdatePolicy
  source: 'label' | 'container' | 'stack' | 'default'
  own: boolean
}

export interface AutoUpdateState {
  settings: AutoUpdateSettings
  next_run: number | null
  last_run: number | null
  last_result: { updated?: number; failed?: number; available?: number; error?: string } | null
  held: string[]
  job: string | null
  containers: UpdateTarget[]
  can_manage: boolean
}

export type UpdateEntryKind = 'available' | 'updated' | 'rolled_back' | 'failed' | 'held'
export interface UpdateEntry {
  seq: number
  t: number
  kind: UpdateEntryKind
  image: string
  containers: string[]
  /** English summary (used for notifications). */
  message: string
  from?: string
  to?: string
  reason?: string
}

export interface UpdateAlertSettings {
  notifiers: string[]
  available: boolean
  updated: boolean
  problems: boolean
}

export function entryLook(kind: UpdateEntryKind): { icon: string; color: string } {
  switch (kind) {
    case 'updated':
      return { icon: 'i-lucide-circle-check', color: 'text-success' }
    case 'rolled_back':
      return { icon: 'i-lucide-rotate-ccw', color: 'text-warning' }
    case 'failed':
      return { icon: 'i-lucide-circle-x', color: 'text-error' }
    case 'held':
      return { icon: 'i-lucide-circle-pause', color: 'text-warning' }
    default:
      return { icon: 'i-lucide-arrow-up-circle', color: 'text-info' }
  }
}

/** "04:00" ↔ minutes after midnight. */
export const pad2 = (n: number) => String(n).padStart(2, '0')
export const minuteToTime = (m: number) => `${pad2(Math.floor(m / 60))}:${pad2(m % 60)}`
export function timeToMinute(s: string): number {
  const [h, m] = s.split(':').map(Number)
  return (h ?? 0) * 60 + (m ?? 0)
}

/** Short weekday names, Monday first, in the panel language. */
export function weekdayNames(): string[] {
  const base = new Date(Date.UTC(2026, 11, 14))
  return Array.from({ length: 7 }, (_, i) => new Date(base.getTime() + i * 86400000).toLocaleDateString(intlLocale(), { weekday: 'short', timeZone: 'UTC' }))
}
