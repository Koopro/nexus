import type { Snapshot } from '../composables/types'

export type ReportedDisk = Snapshot['disks'][number]
export type StorageLevel = 'normal' | 'warning' | 'critical'

/** Treat available space as capacity usable by applications, not raw filesystem free bytes. */
export function diskCapacity(disk: ReportedDisk) {
  const { total, available } = disk
  if (!Number.isFinite(total) || total <= 0 || !Number.isFinite(available) || available < 0 || available > total) return null
  const used = total - available
  const percent = used / total * 100
  const level: StorageLevel = percent >= 90 ? 'critical' : percent >= 80 ? 'warning' : 'normal'
  // Match the state thresholds even when a value lies just below the next displayed integer.
  return { used, available, percent, displayed: Math.floor(percent + 1e-10), level }
}

export function dockerStorageBytes(value: number | null | undefined): number | null {
  return typeof value === 'number' && Number.isFinite(value) && value >= 0 ? value : null
}
