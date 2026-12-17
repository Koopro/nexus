/** Panel accounts and roles. Each role can do everything the roles before it can. */
export type Role = 'viewer' | 'operator' | 'admin'
export const ROLES: Role[] = ['viewer', 'operator', 'admin']

export interface User {
  id: string
  username: string
  role: Role
  two_factor: boolean
  recovery_left: number
  disabled: boolean
  created: number
  last_login: number | null
  /** Only in the admin list. */
  sessions?: number
}

export interface SessionInfo {
  id: string
  created: number
  last_seen: number
  ip: string | null
  agent: string
  current: boolean
}

export interface AuditEntry {
  ts: number
  user?: string
  ip?: string
  action: string
  target?: string
  ok: boolean
  status?: number
}

/** The signed-in account. Null before it is known or when signed in with a token. */
export function useMe() {
  const me = useState<User | null>('me', () => null)
  /** At least this role. */
  const can = (role: Role) => !!me.value && ROLES.indexOf(me.value.role) >= ROLES.indexOf(role)
  return { me, can }
}

/** "Firefox on Windows" from a user agent, for the list of signed-in devices. */
export function describeAgent(ua: string): string {
  if (!ua) return '?'
  const browser =
    /Edg\//.test(ua) ? 'Edge'
    : /OPR\//.test(ua) ? 'Opera'
    : /Firefox\//.test(ua) ? 'Firefox'
    : /Chrome\//.test(ua) ? 'Chrome'
    : /Safari\//.test(ua) ? 'Safari'
    : (ua.split(/[ /]/)[0] ?? '?')
  const os =
    /Windows/.test(ua) ? 'Windows'
    : /iPhone|iPad/.test(ua) ? 'iOS'
    : /Android/.test(ua) ? 'Android'
    : /Mac OS X/.test(ua) ? 'macOS'
    : /Linux/.test(ua) ? 'Linux'
    : ''
  return os ? `${browser} · ${os}` : browser
}

/** Date and time of a unix timestamp in the panel's language. */
export function formatWhen(unix: number | null | undefined): string {
  if (!unix) return tr('format.never')
  const ms = unix * 1000
  if (Date.now() - ms < 24 * 3600 * 1000) return relativeTime(ms)
  return new Date(ms).toLocaleString(intlLocale(), { dateStyle: 'medium', timeStyle: 'short' })
}
