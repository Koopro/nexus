/** Updating Nexus itself on the hub and every linked machine (agent: selfupdate/). */

export type UpdateStep = 'waiting' | 'installing' | 'restarting' | 'done' | 'failed'
/** Why a machine can't update itself. `old`: its Nexus predates self-update. */
export type UpdateBlocker = 'off' | 'os' | 'container' | 'arch' | 'nokey' | 'old'

export interface UpdateMachine {
  id: string
  name: string
  local: boolean
  version: string | null
  arch: string | null
  can_install: boolean
  blocker: UpdateBlocker | null
  error: string | null
  on_hold?: boolean
}

export interface NexusUpdateState {
  current: string
  latest: { version: string; url: string; published: string; notes: string; building: boolean } | null
  available: boolean
  /** A newer release is published but its files are still being built. */
  building: boolean
  checked: number | null
  error: string | null
  auto_check: boolean
  /** Key id releases are checked against; null when this build can't check signatures. */
  verifies: string | null
  machines: UpdateMachine[]
  holds_unavailable?: boolean
  rollout: {
    version: string
    started: number
    finished: number | null
    nodes: { id: string; name: string; step: UpdateStep; message: string }[]
    held?: { id: string; name: string }[]
  } | null
}

/** Shared between the sidebar badge and the update page. */
export function useNexusUpdate() {
  const state = useState<NexusUpdateState | null>('nexus-update', () => null)
  const running = computed(() => !!state.value?.rollout && !state.value.rollout.finished)

  async function refresh() {
    state.value = await api<NexusUpdateState>('/api/update')
    return state.value
  }
  async function check() {
    state.value = await api<NexusUpdateState>('/api/update/check', { method: 'POST' })
    return state.value
  }
  async function apply(nodes: string[], version: string) {
    await api('/api/update/apply', { method: 'POST', body: { nodes, version } })
    return refresh()
  }
  async function setHold(id: string, hold: boolean) {
    const result = await api<{ id: string; on_hold: boolean }>(`/api/update/holds/${encodeURIComponent(id)}`, {
      method: 'PUT', body: { hold },
    })
    if (state.value) state.value = { ...state.value, machines: state.value.machines.map((m) =>
      m.id === result.id ? { ...m, on_hold: result.on_hold } : m,
    ) }
  }
  return { state, running, refresh, check, apply, setHold }
}

/** Compares two versions like 2.0.0-alpha.3 (enough for "is this machine behind?"). */
export function versionBehind(have: string | null, latest: string | null | undefined): boolean {
  if (!have || !latest) return false
  const split = (v: string) => {
    const [core = '', pre] = v.replace(/^v/, '').split('-', 2)
    return { nums: core.split('.').map(Number), pre }
  }
  const a = split(have)
  const b = split(latest)
  for (let i = 0; i < 3; i++) {
    const d = (a.nums[i] ?? 0) - (b.nums[i] ?? 0)
    if (d) return d < 0
  }
  if (a.pre === b.pre) return false
  if (!a.pre) return false
  if (!b.pre) return true
  const pa = a.pre.split('.')
  const pb = b.pre.split('.')
  for (let i = 0; i < Math.max(pa.length, pb.length); i++) {
    const x = pa[i]
    const y = pb[i]
    if (x === undefined) return true
    if (y === undefined) return false
    if (x === y) continue
    const nx = Number(x)
    const ny = Number(y)
    if (!Number.isNaN(nx) && !Number.isNaN(ny)) return nx < ny
    return x < y
  }
  return false
}
