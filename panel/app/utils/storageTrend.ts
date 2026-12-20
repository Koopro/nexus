import type { ReportedDisk } from './storage'

const WINDOW_SECONDS = 30 * 60
const MIN_SPAN_SECONDS = 60
const MIN_SPACING_SECONDS = 30
const MAX_SNAPSHOT_GAP_SECONDS = 20
const CLOCK_TOLERANCE_SECONDS = 5
const MIN_CHANGE_BYTES = 64 * 1024 ** 2
export const MAX_TREND_DISKS = 128

interface TrendNode {
  id: string
  timestamp: number
  observedAt: number
  uptime: number
  disks: ReportedDisk[]
}

interface Point { t: number; used: number }
interface Series { total: number; points: Point[] }
interface NodeSeries {
  timestamp: number
  firstReceipt: number
  boot: number
  disks: Map<string, Series>
}
export type StorageTrendState = Map<string, NodeSeries>

export function trendDiskKey(disk: ReportedDisk) {
  return JSON.stringify([disk.mount, disk.name, disk.fs])
}

/** All input comes from already observed host snapshots. No new requests, timer or persistence. */
export function updateStorageTrend(previous: StorageTrendState, ready: TrendNode[], now: number): StorageTrendState {
  const next: StorageTrendState = new Map()
  let tracked = 0
  for (const n of ready) {
    if (!Number.isSafeInteger(n.timestamp) || n.timestamp <= 0 || !Number.isSafeInteger(n.uptime) || n.uptime <= 0
      || !Number.isFinite(n.observedAt) || n.observedAt > now || now - n.observedAt > MAX_SNAPSHOT_GAP_SECONDS * 1000) continue
    const old = previous.get(n.id)
    const boot = n.timestamp - n.uptime
    const receiptSpan = old ? (n.observedAt - old.firstReceipt) / 1000 : 0
    const sampleSpan = old ? n.timestamp - old.timestamp : 0
    // Don't infer continuity across missing samples, clocks moving, reboots or cached responses.
    if (old && (receiptSpan < 0 || sampleSpan < 0 || sampleSpan === 0 && receiptSpan > MAX_SNAPSHOT_GAP_SECONDS)) continue
    const continuous = old && Math.abs(boot - old.boot) <= CLOCK_TOLERANCE_SECONDS
      && receiptSpan <= MAX_SNAPSHOT_GAP_SECONDS && sampleSpan <= MAX_SNAPSHOT_GAP_SECONDS
      && (sampleSpan === 0 || Math.abs(sampleSpan - receiptSpan) <= CLOCK_TOLERANCE_SECONDS)
    const disks = new Map<string, Series>()
    const seen = new Set<string>()
    const ambiguous = new Set<string>()
    for (const disk of n.disks) {
      if (disk.removable || !disk.name || !disk.fs || !disk.mount || disk.name.length > 1024 || disk.mount.length > 1024 || disk.fs.length > 128
        || !Number.isSafeInteger(disk.total) || !Number.isSafeInteger(disk.available)
        || disk.total <= 0 || disk.available < 0 || disk.available > disk.total) continue
      const key = trendDiskKey(disk)
      if (seen.has(key)) ambiguous.add(key)
      seen.add(key)
      if (tracked + disks.size >= MAX_TREND_DISKS || ambiguous.has(key)) continue
      const prior = continuous ? old.disks.get(key) : undefined
      const points = prior?.total === disk.total ? prior.points : []
      const last = points.at(-1)
      const nextPoints = !last || n.timestamp - last.t >= MIN_SPACING_SECONDS
        ? [...points.filter(p => p.t >= n.timestamp - WINDOW_SECONDS), { t: n.timestamp, used: disk.total - disk.available }]
        : points
      disks.set(key, { total: disk.total, points: nextPoints })
    }
    for (const key of ambiguous) disks.delete(key)
    tracked += disks.size
    if (!disks.size) continue
    next.set(n.id, {
      boot, timestamp: n.timestamp,
      firstReceipt: old && sampleSpan === 0 ? old.firstReceipt : n.observedAt,
      disks,
    })
    if (tracked >= MAX_TREND_DISKS) break
  }
  return next
}

export function observedStorageTrend(state: StorageTrendState, node: string, disk: ReportedDisk) {
  const series = state.get(node)?.disks.get(trendDiskKey(disk))
  if (!series || series.total !== disk.total || series.points.length < 3) return null
  const first = series.points[0]!
  const last = series.points.at(-1)!
  const span = last.t - first.t
  if (span < MIN_SPAN_SECONDS) return null
  const delta = last.used - first.used
  const direction = delta >= MIN_CHANGE_BYTES ? 'growing' : delta <= -MIN_CHANGE_BYTES ? 'shrinking' : 'stable'
  return { direction, delta, minutes: Math.floor(span / 60) }
}
