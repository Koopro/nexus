import type { ActiveAlert } from '../composables/useAlerts'

/** Preserve every alert even when the offline parent was hidden by a filter or has resolved. */
export function groupedAlertRows(active: ActiveAlert[], group: boolean) {
  const anchors = new Map<string, ActiveAlert>()
  if (group) {
    for (const a of active) {
      if (a.metric === 'offline') {
        const existing = anchors.get(a.machine)
        if (!existing || a.since < existing.since) anchors.set(a.machine, a)
      }
    }
  }
  const children = new Map<ActiveAlert, ActiveAlert[]>()
  const grouped = new Set<ActiveAlert>()
  for (const a of active) {
    const anchor = a.related_offline_machine ? anchors.get(a.related_offline_machine) : undefined
    if (a.metric !== 'container' || !anchor || anchor.since > a.since) continue
    const siblings = children.get(anchor) ?? []
    siblings.push(a)
    children.set(anchor, siblings)
    grouped.add(a)
  }
  return active.filter(a => !grouped.has(a)).map(alert => ({ alert, children: children.get(alert) ?? [] }))
}
