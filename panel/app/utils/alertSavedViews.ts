export type AlertViewStatus = 'all' | 'open' | 'recovered'
export interface AlertViewFilter { machine: string; status: AlertViewStatus }
export interface AlertSavedView extends AlertViewFilter { label: string }

export const DEFAULT_ALERT_VIEW: AlertViewFilter = { machine: '', status: 'all' }
export const MAX_ALERT_VIEWS = 12

export function alertViewKey(userId: string): string | null {
  return /^[\w-]{1,128}$/.test(userId) ? `nexus.alert-views.v1.${userId}` : null
}

export function safeAlertView(value: unknown): AlertSavedView | null {
  if (!value || typeof value !== 'object') return null
  const { machine, status, label } = value as Record<string, unknown>
  if (typeof machine !== 'string' || (machine !== '' && !/^[\w.-]{1,128}$/.test(machine))
      || (status !== 'all' && status !== 'open' && status !== 'recovered')
      || typeof label !== 'string' || /[\p{Cc}\p{Cf}]/u.test(label)) return null
  const normalized = label.trim()
  if (!normalized || Array.from(normalized).length > 48) return null
  return { machine, status, label: normalized }
}

export function readAlertViews(raw: string | null): AlertSavedView[] {
  if (!raw || raw.length > 12_288) return []
  try {
    const data: unknown = JSON.parse(raw)
    if (!Array.isArray(data)) return []
    const result: AlertSavedView[] = []
    for (const value of data.slice(0, MAX_ALERT_VIEWS)) {
      const row = safeAlertView(value)
      if (row && !result.some((p) => p.label === row.label)) result.push(row)
    }
    return result
  } catch { return [] }
}

export function filterAlertRows<A extends { machine: string }, H extends { machine: string; firing: boolean }>(
  active: A[], history: H[], filter: AlertViewFilter,
) {
  const match = (row: { machine: string }) => !filter.machine || row.machine === filter.machine
  return {
    active: filter.status === 'recovered' ? [] : active.filter(match),
    history: filter.status === 'open' ? [] : history.filter((row) => match(row) && (filter.status !== 'recovered' || !row.firing)),
  }
}
