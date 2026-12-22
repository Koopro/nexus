import type { UpdateEntry } from '../composables/autoupdate'
import type { AlertEvent } from '../composables/useAlerts'
import type { BackupPlan } from '../composables/useBackups'

export const TIMELINE_LIMIT = 100
export const TIMELINE_SOURCES = ['incidents', 'updates', 'backups'] as const
export type TimelineSource = typeof TIMELINE_SOURCES[number]
export type TimelineFilter = 'all' | TimelineSource
export type TimelineHours = 24 | 168
export type TimelineRow = {
  source: TimelineSource
  key: string
  t: number
  titleKey: string
  subject: string
  link: string
  tone: 'success' | 'warning' | 'error'
}

type Histories = {
  incidents?: AlertEvent[]
  updates?: UpdateEntry[]
  backups?: BackupPlan[]
}

function label(value: string) {
  return typeof value === 'string' ? value.replace(/[\p{Cc}\p{Cf}]/gu, '').trim().slice(0, 160) : ''
}

const metrics = new Set(['offline', 'cpu', 'memory', 'disk', 'temperature', 'container', 'restarts', 'newdevice', 'plugin'])

/** A deliberate allowlist: never project raw messages, errors, paths, or any audit entry. */
export function timelineRows(node: string, histories: Histories): TimelineRow[] {
  return [
    ...(histories.incidents ?? []).flatMap((e, i): TimelineRow[] =>
      e.machine === node && metrics.has(e.metric) && typeof e.firing === 'boolean' ? [{
        source: 'incidents', key: `incident-${i}`, t: e.time,
        titleKey: e.firing && e.metric === 'container' ? 'machineTimeline.outcome.containerDown'
          : `alerts.${e.firing ? 'firing' : 'resolved'}.${e.metric}`,
        subject: label(e.subject), link: '/alerts#alert-history', tone: e.metric === 'newdevice' ? 'warning' : e.firing ? 'error' : 'success',
      }] : []),
    ...(histories.updates ?? []).flatMap((e, i): TimelineRow[] =>
      e.kind === 'updated' || e.kind === 'failed' || e.kind === 'rolled_back' ? [{
        source: 'updates', key: `update-${i}`, t: e.t, titleKey: `updates.history.kind.${e.kind}`,
        subject: (Array.isArray(e.containers) ? e.containers.slice(0, 6).map(label).filter(Boolean).join(', ').slice(0, 160) : '') || label(e.image),
        link: '/nodes/' + encodeURIComponent(node) + '/updates#update-history',
        tone: e.kind === 'updated' ? 'success' : e.kind === 'failed' ? 'error' : 'warning',
      }] : []),
    ...(histories.backups ?? []).flatMap((p, i): TimelineRow[] =>
      p.node === node && p.last && typeof p.last.ok === 'boolean' && /^[a-z0-9][a-z0-9-]*$/.test(p.id) ? [{
        source: 'backups', key: `backup-${i}`, t: p.last.finished,
        titleKey: `machineTimeline.outcome.${p.last.ok ? 'backupOk' : 'backupFailed'}`,
        subject: label(p.name), link: `/backups/${p.id}#backup-history`, tone: p.last.ok ? 'success' : 'error',
      }] : []),
  ]
}

export function visibleTimeline(rows: TimelineRow[], now: number, hours: TimelineHours, filter: TimelineFilter) {
  const cutoff = now - hours * 3600
  const matching = rows.filter(e => (filter === 'all' || filter === e.source)
    && Number.isSafeInteger(e.t) && e.t >= cutoff && e.t <= now)
    .sort((a, b) => b.t - a.t)
  return { entries: matching.slice(0, TIMELINE_LIMIT), capped: matching.length > TIMELINE_LIMIT }
}
