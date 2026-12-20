import type { BackupPlan } from '../composables/useBackups'
import type { VolumeRow } from '../composables/docker'

export type CoverageStatus = 'noPlan' | 'noSuccess' | 'unknown' | 'confirmed'
type CoveragePlan = Pick<BackupPlan, 'id' | 'name' | 'node' | 'items' | 'last' | 'last_success' | 'coverage_run' | 'max_age_hours' | 'paused'>
type CoverageVolume = Pick<VolumeRow, 'name' | 'created'>

export interface CoverageRow {
  name: string
  plans: CoveragePlan[]
  status: CoverageStatus
  finished: number | null
  reason: 'plansUnavailable' | 'evidenceMissing' | 'volumeIdentity' | 'olderThanVolume' | 'overdue' | null
}

const rank: Record<CoverageStatus, number> = { noPlan: 0, noSuccess: 1, unknown: 2, confirmed: 3 }

function volumeCreated(value: string | null): number {
  // Docker's creation timestamp is RFC 3339; never assume a timezone for a partial date.
  return value && /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d+)?(Z|[+-]\d{2}:\d{2})$/i.test(value)
    ? Date.parse(value)
    : NaN
}

function evidence(p: CoveragePlan, created: number, asOf: number): Pick<CoverageRow, 'status' | 'finished' | 'reason'> {
  if (p.last_success === null && p.coverage_run === null && p.last?.ok !== true) {
    return { status: 'noSuccess', finished: null, reason: null }
  }
  const run = p.coverage_run
  if (!run || !Number.isSafeInteger(run.started) || run.started <= 0 ||
    !Number.isSafeInteger(run.finished) || run.finished < run.started ||
    run.finished !== p.last_success || run.finished * 1000 > asOf ||
    !Number.isSafeInteger(p.max_age_hours) || p.max_age_hours < 0) {
    return { status: 'unknown', finished: null, reason: 'evidenceMissing' }
  }
  if (!Number.isFinite(created) || created <= 0 || created > asOf) {
    return { status: 'unknown', finished: run.finished, reason: 'volumeIdentity' }
  }
  // Start, not finish: a volume created while a run was already in progress is not evidence.
  if (run.started * 1000 <= created) {
    return { status: 'unknown', finished: run.finished, reason: 'olderThanVolume' }
  }
  if (p.max_age_hours > 0 && asOf - run.finished * 1000 >= p.max_age_hours * 3600000) {
    return { status: 'unknown', finished: run.finished, reason: 'overdue' }
  }
  return { status: 'confirmed', finished: run.finished, reason: null }
}

/** A list response that cannot prove complete plan coverage must not be used to claim no plan. */
export function validCoveragePlans(value: unknown): value is CoveragePlan[] {
  return Array.isArray(value) && value.every(p =>
    p && typeof p.id === 'string' && /^[a-f0-9]{8}$/.test(p.id) &&
    typeof p.name === 'string' && typeof p.node === 'string' && Array.isArray(p.items) &&
    p.items.every((i: unknown) => i && typeof i === 'object' && 'kind' in i && typeof i.kind === 'string' &&
      (i.kind !== 'volume' || ('name' in i && typeof i.name === 'string' && i.name.length > 0))),
  )
}

export function validCoverageVolumes(value: unknown): value is CoverageVolume[] {
  return Array.isArray(value) && value.every(v => v && typeof v.name === 'string' && v.name.length > 0 &&
    (v.created == null || typeof v.created === 'string'))
}

/** Index once, by exact Docker volume name on the selected node. No guessed stack/path matches. */
export function backupCoverage(node: string, volumes: CoverageVolume[], plans: CoveragePlan[] | null, asOf: number): CoverageRow[] {
  const index = new Map<string, CoveragePlan[]>()
  for (const p of plans ?? []) {
    if (p.node !== node) continue
    for (const name of new Set(p.items.flatMap(i => i.kind === 'volume' ? [i.name] : []))) {
      const current = index.get(name)
      if (current) current.push(p)
      else index.set(name, [p])
    }
  }
  return volumes.map((volume): CoverageRow => {
    const matches = index.get(volume.name) ?? []
    const row = { name: volume.name, plans: matches }
    if (!plans) return { ...row, status: 'unknown', finished: null, reason: 'plansUnavailable' }
    if (matches.length === 0) return { ...row, status: 'noPlan', finished: null, reason: null }
    const created = volumeCreated(volume.created)
    const candidates = matches.map(p => evidence(p, created, asOf))
    const newest = (a: CoverageRow['finished'], b: CoverageRow['finished']) => (b ?? 0) - (a ?? 0)
    const confirmed = candidates.filter(c => c.status === 'confirmed').sort((a, b) => newest(a.finished, b.finished))[0]
    const uncertain = candidates.filter(c => c.status === 'unknown').sort((a, b) => newest(a.finished, b.finished))[0]
    return { ...row, ...(confirmed ?? uncertain ?? { status: 'noSuccess', finished: null, reason: null }) }
  }).sort((a, b) => rank[a.status] - rank[b.status] || a.name.localeCompare(b.name))
}
