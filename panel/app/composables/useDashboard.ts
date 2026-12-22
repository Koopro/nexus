import { LOCAL_LETTER_ICON } from '~/utils/homepageImport'

/**
 * The start dashboard: tiles and widgets the user arranges, plus the panel's look (accent color,
 * gray tone, corners). Saved on the hub (PUT /api/dashboard) so every browser sees the same.
 */

export type WidgetType = 'app' | 'bookmarks' | 'clock' | 'health' | 'machine' | 'containers' | 'notes' | 'search' | 'wake' | 'plugin'

interface Base {
  id: string
  type: WidgetType
  /** Columns and rows the tile spans in the grid. */
  w: number
  h: number
}
export interface AppWidget extends Base {
  type: 'app'
  name: string
  url: string
  /** Icon-set name ("jellyfin") or an image URL. Empty: guessed from the name, then the favicon. */
  icon?: string
  description?: string
  /** Check every 30 s whether the app answers. */
  ping?: boolean
}
export interface Bookmark {
  name: string
  url: string
  icon?: string
}
export interface BookmarksWidget extends Base {
  type: 'bookmarks'
  title: string
  links: Bookmark[]
}
export interface ClockWidget extends Base {
  type: 'clock'
  seconds?: boolean
  /** IANA time zone, empty for the browser's. */
  timezone?: string
  label?: string
}
export interface HealthWidget extends Base {
  type: 'health'
}
export interface MachineWidget extends Base {
  type: 'machine'
  node: string
}
export interface ContainersWidget extends Base {
  type: 'containers'
  /** Empty for all machines. */
  node?: string
}
export interface NotesWidget extends Base {
  type: 'notes'
  title?: string
  text: string
}
export interface SearchWidget extends Base {
  type: 'search'
  engine: string
}
export interface WakeWidget extends Base {
  type: 'wake'
  title?: string
  /** Saved Wake-on-LAN devices to show; empty for all. */
  targets?: string[]
}
export interface PluginWidget extends Base {
  type: 'plugin'
  /** Machine and connection id. */
  node: string
  connection: string
}
export type Widget =
  | AppWidget
  | BookmarksWidget
  | ClockWidget
  | HealthWidget
  | MachineWidget
  | ContainersWidget
  | NotesWidget
  | SearchWidget
  | WakeWidget
  | PluginWidget

export interface Appearance {
  primary: string
  neutral: string
  /** Corner radius in rem. */
  radius: number
  /** Where "/" leads after sign-in. */
  start: 'overview' | 'dashboard'
  /** Simple view (see useSimple). */
  simple?: boolean
}

export interface DashboardDoc {
  version: 1
  title?: string
  appearance: Appearance
  widgets: Widget[]
}

export const PRIMARY_COLORS = ['emerald', 'green', 'teal', 'cyan', 'sky', 'blue', 'indigo', 'violet', 'purple', 'fuchsia', 'pink', 'rose', 'red', 'orange', 'amber', 'lime'] as const
export const NEUTRAL_COLORS = ['zinc', 'slate', 'gray', 'neutral', 'stone'] as const
export const RADII = [0, 0.25, 0.5, 0.75, 1] as const

export const SEARCH_ENGINES: Record<string, { name: string; url: string }> = {
  duckduckgo: { name: 'DuckDuckGo', url: 'https://duckduckgo.com/?q=%s' },
  google: { name: 'Google', url: 'https://www.google.com/search?q=%s' },
  bing: { name: 'Bing', url: 'https://www.bing.com/search?q=%s' },
  startpage: { name: 'Startpage', url: 'https://www.startpage.com/do/search?q=%s' },
  ecosia: { name: 'Ecosia', url: 'https://www.ecosia.org/search?q=%s' },
  youtube: { name: 'YouTube', url: 'https://www.youtube.com/results?search_query=%s' },
}

export const DEFAULT_APPEARANCE: Appearance = { primary: 'emerald', neutral: 'zinc', radius: 0.5, start: 'overview' }

/** Grid sizes a widget may take, smallest first; the first is its default. */
export const WIDGET_SIZES: Record<WidgetType, [number, number][]> = {
  app: [[1, 1], [2, 1], [2, 2]],
  bookmarks: [[2, 2], [2, 3], [3, 2], [4, 2]],
  clock: [[2, 1], [2, 2], [1, 1]],
  health: [[4, 2], [3, 2], [6, 2], [4, 3]],
  machine: [[2, 2], [3, 2], [2, 3]],
  containers: [[2, 2], [2, 3], [3, 3]],
  notes: [[2, 2], [2, 3], [3, 2], [4, 3]],
  search: [[4, 1], [3, 1], [6, 1], [2, 1]],
  wake: [[2, 2], [2, 3], [3, 2], [4, 2]],
  plugin: [[2, 2], [2, 1], [3, 2]],
}

export function newWidget(type: WidgetType, extra: Partial<Widget> = {}): Widget {
  const [w, h] = WIDGET_SIZES[type][0]!
  // Not crypto.randomUUID(): it only exists on HTTPS or localhost, and the panel is usually
  // opened over plain http on the LAN. getRandomValues works everywhere.
  const id = Array.from(crypto.getRandomValues(new Uint8Array(4)), (b) => b.toString(16).padStart(2, '0')).join('')
  const base = { id, w, h }
  const byType: Record<WidgetType, Widget> = {
    app: { ...base, type: 'app', name: '', url: '', ping: true },
    bookmarks: { ...base, type: 'bookmarks', title: tr('dashboard.defaults.bookmarks'), links: [] },
    clock: { ...base, type: 'clock' },
    health: { ...base, type: 'health' },
    machine: { ...base, type: 'machine', node: 'local' },
    containers: { ...base, type: 'containers' },
    notes: { ...base, type: 'notes', text: '' },
    search: { ...base, type: 'search', engine: 'duckduckgo' },
    wake: { ...base, type: 'wake' },
    plugin: { ...base, type: 'plugin', node: '', connection: '' },
  }
  return { ...byType[type], ...extra } as Widget
}

/** A first dashboard: health at a glance, a clock and search, so it is useful before any app is added. */
function starter(): DashboardDoc {
  return {
    version: 1,
    appearance: { ...DEFAULT_APPEARANCE },
    widgets: [newWidget('search'), newWidget('clock'), newWidget('health')],
  }
}

function normalize(raw: unknown): DashboardDoc {
  const d = raw && typeof raw === 'object' ? (raw as Partial<DashboardDoc>) : null
  if (!d || !Array.isArray(d.widgets)) return starter()
  return {
    version: 1,
    title: d.title,
    appearance: { ...DEFAULT_APPEARANCE, ...d.appearance },
    widgets: d.widgets.filter((w) => w && typeof w === 'object' && w.type in WIDGET_SIZES),
  }
}

const LOOK_CACHE = 'nexus-appearance'

export function useDashboard() {
  const doc = useState<DashboardDoc | null>('dashboard', () => null)
  const saved = useState<boolean>('dashboard-saved', () => false)

  async function load() {
    doc.value = normalize(await api<unknown>('/api/dashboard'))
    saved.value = true
    applyAppearance(doc.value.appearance)
    return doc.value
  }
  async function save(next: DashboardDoc) {
    await api('/api/dashboard', { method: 'PUT', body: next as unknown as Record<string, unknown> })
    doc.value = next
    applyAppearance(next.appearance)
  }
  return { doc, load, save }
}

/** Applies colors and corners now; also remembered in the browser so the next load starts right. */
export function applyAppearance(a: Appearance) {
  const config = useAppConfig()
  config.ui.colors.primary = a.primary
  config.ui.colors.neutral = a.neutral
  if (import.meta.client) {
    document.documentElement.style.setProperty('--ui-radius', `${a.radius}rem`)
    localStorage.setItem(LOOK_CACHE, JSON.stringify(a))
  }
}

export function cachedAppearance(): Appearance | null {
  try {
    const a = JSON.parse(localStorage.getItem(LOOK_CACHE) ?? 'null')
    return a ? { ...DEFAULT_APPEARANCE, ...a } : null
  } catch {
    return null
  }
}

/** "Jellyfin Server" → "jellyfin-server", the naming of the icon set. */
export function iconSlug(name: string): string {
  return name
    .toLowerCase()
    .normalize('NFKD')
    .replace(/[\u0300-\u036f]/g, '')
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-|-$/g, '')
}

/** Icon sources to try in order: the chosen one, then a guess from the name, then the site's favicon. */
export function iconCandidates(icon: string | undefined, name: string, url: string): string[] {
  if (icon === LOCAL_LETTER_ICON) return []
  const out: string[] = []
  if (icon?.trim()) out.push(icon.trim())
  else {
    const slug = iconSlug(name)
    if (slug) out.push(slug)
    try {
      const u = new URL(url)
      if (u.protocol === 'http:' || u.protocol === 'https:') out.push(`${u.origin}/favicon.ico`)
    } catch {
      /* not a URL yet */
    }
  }
  return out.map((src) => `/api/dashboard/icon?src=${encodeURIComponent(src)}`)
}

/** Adds http:// when the user typed a bare host such as 192.168.1.20:8096. */
export function normalizeUrl(u: string): string {
  const t = u.trim()
  if (!t) return t
  return /^[a-z][a-z0-9+.-]*:\/\//i.test(t) ? t : `http://${t}`
}

export interface AppStatus {
  url: string
  up: boolean
  status?: number
  ms?: number
  error?: string
}

/** Asks the hub every 30 s whether the apps with a status check answer. */
export function useAppStatus(urls: () => string[]) {
  const status = ref<Record<string, AppStatus>>({})
  let timer: ReturnType<typeof setTimeout> | undefined
  let stopped = false
  async function tick() {
    clearTimeout(timer)
    const list = [...new Set(urls())].slice(0, 64)
    if (list.length && document.visibilityState === 'visible') {
      try {
        const res = await api<AppStatus[]>('/api/dashboard/ping', { method: 'POST', body: { urls: list } })
        status.value = Object.fromEntries(res.map((r) => [r.url, r]))
      } catch {
        /* keep the last answer */
      }
    }
    if (!stopped) timer = setTimeout(tick, 30_000)
  }
  onMounted(tick)
  watch(() => urls().join('\n'), () => tick())
  onBeforeUnmount(() => {
    stopped = true
    clearTimeout(timer)
  })
  return status
}
