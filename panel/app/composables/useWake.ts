/** Wake-on-LAN: saved devices with optional weekly schedules, and one-off wakes (hub: /api/wake). */

export interface WakeSchedule {
  enabled: boolean
  /** Weekdays, 0 = Monday. */
  days: number[]
  /** Minutes after midnight, local time. */
  minute: number
  utc_offset: number
}

export interface WakeTarget {
  id: string
  name: string
  mac: string
  ip?: string | null
  /** Machine to send from; empty picks one in the device's network. */
  via?: string | null
  /** The Nexus machine this device is. */
  node?: string | null
  port: number
  schedule?: WakeSchedule | null
}

export interface LastWake {
  at: number
  ok: boolean
  via: string | null
  message: string | null
  scheduled: boolean
}

export interface WakeList {
  targets: WakeTarget[]
  last: Record<string, LastWake>
}

export interface WakeResult {
  ok: boolean
  via: string | null
  mac?: string
  target?: string
}

/** The browser's offset from UTC in minutes, east positive, for schedules. */
export function utcOffset(): number {
  return -new Date().getTimezoneOffset()
}

/** Weekday names, Monday first, in the panel language. */
export function weekdayNames(style: 'short' | 'long' = 'short'): string[] {
  const base = new Date(Date.UTC(2026, 11, 14))
  return Array.from({ length: 7 }, (_, i) => new Date(base.getTime() + i * 86400000).toLocaleDateString(intlLocale(), { weekday: style, timeZone: 'UTC' }))
}

const pad = (n: number) => String(n).padStart(2, '0')
export function minuteToTime(m: number): string {
  return `${pad(Math.floor(m / 60))}:${pad(m % 60)}`
}

/** "Mon, Wed at 07:30", "Every day at 07:30", "Mon–Fri at 07:30". */
export function scheduleText(s: WakeSchedule): string {
  const time = minuteToTime(s.minute)
  const days = [...s.days].sort()
  const names = weekdayNames()
  let when: string
  if (days.length === 7) when = tr('wake.schedule.everyDay')
  else if (days.join() === '0,1,2,3,4') when = tr('wake.schedule.weekdays')
  else if (days.join() === '5,6') when = tr('wake.schedule.weekends')
  else when = days.map((d) => names[d]).join(', ')
  return tr('wake.schedule.at', { days: when, time })
}

export function useWake() {
  const data = useState<WakeList | null>('wake', () => null)

  async function load() {
    data.value = await api<WakeList>('/api/wake')
    return data.value
  }
  async function save(t: Partial<WakeTarget>) {
    const body = { ...t, port: t.port || 9 } as unknown as Record<string, unknown>
    const saved = t.id
      ? await api<WakeTarget>(`/api/wake/targets/${encodeURIComponent(t.id)}`, { method: 'PUT', body })
      : await api<WakeTarget>('/api/wake/targets', { method: 'POST', body })
    await load()
    return saved
  }
  async function remove(id: string) {
    await api(`/api/wake/targets/${encodeURIComponent(id)}`, { method: 'DELETE' })
    await load()
  }
  /** Wakes a saved device. */
  async function wakeTarget(id: string) {
    const r = await api<LastWake>(`/api/wake/targets/${encodeURIComponent(id)}/send`, { method: 'POST' })
    if (data.value) data.value.last[id] = r
    return r
  }
  /** Wakes any device by MAC, or a Nexus machine by id. */
  async function wake(body: { mac?: string; ip?: string; via?: string; node?: string }) {
    const r = await api<WakeResult>('/api/wake/send', { method: 'POST', body })
    if (body.node) load().catch(() => {})
    return r
  }
  return { data, load, save, remove, wakeTarget, wake }
}

/** Wakes something and tells the user how it went. */
export async function wakeWithToast(name: string, run: () => Promise<{ via: string | null }>) {
  const toast = useToast()
  try {
    const r = await run()
    toast.add({
      title: tr('wake.sent', { name }),
      description: r.via ? tr('wake.sentVia', { via: r.via }) : undefined,
      icon: 'i-lucide-sunrise',
      color: 'success',
    })
    return true
  } catch (e) {
    toast.add({ title: tr('wake.failed', { name }), description: apiError(e), color: 'error' })
    return false
  }
}
