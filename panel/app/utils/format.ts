import { intlLocale, tr } from './i18n'

/** A number in the panel language's style: 1,234.5 in English, 1.234,5 in German. */
export function formatNumber(n: number, digits = 0): string {
  return n.toLocaleString(intlLocale(), { minimumFractionDigits: digits, maximumFractionDigits: digits })
}

export function formatBytes(n: number | undefined | null, digits = 1): string {
  if (n == null || !Number.isFinite(n)) return '–'
  const units = ['B', 'KB', 'MB', 'GB', 'TB', 'PB']
  let i = 0
  let v = n
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024
    i++
  }
  return `${formatNumber(v, i === 0 ? 0 : digits)} ${units[i]}`
}

export function formatRate(n: number | undefined | null): string {
  return n == null ? '–' : `${formatBytes(n)}/s`
}

export function formatPercent(n: number | undefined | null, digits = 0): string {
  return n == null || !Number.isFinite(n) ? '–' : tr('format.percent', { n: formatNumber(n, digits) })
}

export function formatUptime(secs: number | undefined | null): string {
  if (!secs) return '–'
  const d = Math.floor(secs / 86400)
  const h = Math.floor((secs % 86400) / 3600)
  const m = Math.floor((secs % 3600) / 60)
  if (d) return tr('format.uptimeDays', { d, h })
  if (h) return tr('format.uptimeHours', { h, m })
  return tr('format.uptimeMinutes', { m: m || '< 1' })
}

/** A length of time in its largest whole unit: 86400 is "1 day", 5400 is "90 minutes". */
export function formatDuration(secs: number): string {
  const [size, unit] = ([[86400, 'day'], [3600, 'hour'], [60, 'minute']] as const).find(([n]) => secs >= n && secs % n === 0) ?? [1, 'second']
  return new Intl.NumberFormat(intlLocale(), { style: 'unit', unit, unitDisplay: 'long' }).format(secs / size)
}

export function percentOf(used: number, total: number): number {
  return total > 0 ? (used / total) * 100 : 0
}

/**
 * Usage color. Normal load stays neutral so color only shows up when something needs a look.
 */
export function usageColor(pct: number): 'neutral' | 'warning' | 'error' {
  return pct >= 90 ? 'error' : pct >= 80 ? 'warning' : 'neutral'
}

export function relativeTime(ms: number | null | undefined, now = Date.now()): string {
  if (!ms) return tr('format.never')
  const s = Math.max(0, Math.round((now - ms) / 1000))
  if (s < 5) return tr('format.justNow')
  if (s < 60) return tr('format.secondsAgo', { n: s })
  const m = Math.round(s / 60)
  return m < 60 ? tr('format.minutesAgo', { n: m }) : tr('format.hoursAgo', { n: Math.round(m / 60) })
}

export function stateColor(state: string): 'success' | 'warning' | 'error' | 'neutral' | 'info' {
  switch (state) {
    case 'running':
      return 'success'
    case 'paused':
    case 'restarting':
      return 'warning'
    case 'dead':
      return 'error'
    case 'created':
      return 'info'
    default:
      return 'neutral'
  }
}

/** Human name for a mount point: "/" reads as a stray slash on its own. */
export function diskName(mount: string): string {
  return mount === '/' || mount === '/host' ? tr('format.rootDisk') : tr('format.disk', { mount })
}
