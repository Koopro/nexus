/** Docker reports status as English text such as "Up 5 minutes (healthy)" or "Exited (1) 2 hours ago". */
export type StatusUnit = 'second' | 'minute' | 'hour' | 'day' | 'week' | 'month' | 'year'
export interface DockerStatus {
  state: 'up' | 'exited' | 'restarting' | 'created' | 'dead'
  code?: number
  ago?: { n: number; unit: StatusUnit }
  note?: 'healthy' | 'unhealthy' | 'starting' | 'paused'
}

/** Null for text this doesn't know, which the caller then shows as it is. */
export function parseDockerStatus(text: string): DockerStatus | null {
  const m = /^(Up|Exited|Restarting|Created|Dead)(?: \((\d+)\))?(?: (.+?))??(?: ago)?(?: \(([^)]+)\))?$/.exec(text.trim())
  if (!m) return null
  const out: DockerStatus = { state: m[1]!.toLowerCase() as DockerStatus['state'] }
  if (m[2] !== undefined) out.code = Number(m[2])
  if (m[3]) {
    const t = /^(?:(\d+)|About an?|Less than a) (second|minute|hour|day|week|month|year)s?$/.exec(m[3])
    if (!t) return null
    out.ago = { n: t[1] ? Number(t[1]) : 1, unit: t[2] as StatusUnit }
  }
  if (m[4]) {
    const note = m[4].toLowerCase().replace(/^health: /, '')
    if (!['healthy', 'unhealthy', 'starting', 'paused'].includes(note)) return null
    out.note = note as DockerStatus['note']
  }
  return out
}
