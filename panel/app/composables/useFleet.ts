import type { Container, NodeEntry, Snapshot } from './types'

export interface NodeState {
  node: NodeEntry
  system: Snapshot | null
  containers: Container[] | null
  error: string | null
  /** Time of the last successful system read, ms. */
  seenAt: number | null
  loading: boolean
}

export interface Issue {
  level: 'error' | 'warning'
  node: string
  nodeName: string
  title: string
  to: string
  /** What following the link does, shown as the row's call to action. */
  action: string
}

/** Exit code from a Docker status line like "Exited (137) 2 hours ago". */
export function exitCode(c: Container): number | null {
  const m = /^Exited \((\d+)\)/.exec(c.status)
  return m ? Number(m[1]) : null
}

export function containerHealth(c: Container): 'ok' | 'failed' | 'stopped' | 'paused' | 'unhealthy' {
  if (c.state === 'running') return /unhealthy/.test(c.status) ? 'unhealthy' : 'ok'
  if (c.state === 'paused') return 'paused'
  if (c.state === 'dead' || c.state === 'restarting') return 'failed'
  const code = exitCode(c)
  // 0 = stopped on purpose; 137/143 = killed by `docker stop`.
  return code != null && ![0, 137, 143].includes(code) ? 'failed' : 'stopped'
}

/**
 * One poller for every node, shared by the sidebar, overview and command palette,
 * so each node is asked once every few seconds no matter how many views show it.
 */
export function useFleet() {
  const { nodes } = useNodes()
  const states = useState<Record<string, NodeState>>('fleet', () => ({}))

  const list = computed(() =>
    nodes.value.map(
      (n) =>
        states.value[n.id] ?? { node: n, system: null, containers: null, error: null, seenAt: null, loading: true },
    ),
  )

  const issues = computed<Issue[]>(() => {
    const out: Issue[] = []
    for (const s of list.value) {
      const base = { node: s.node.id, nodeName: s.node.name }
      if (s.error && !s.loading) {
        out.push({ ...base, level: 'error', title: 'Machine is unreachable', to: `/nodes/${s.node.id}`, action: 'Troubleshoot' })
        continue
      }
      const sys = s.system
      if (sys) {
        for (const d of sys.disks) {
          const pct = percentOf(d.total - d.available, d.total)
          if (pct >= 90) out.push({ ...base, level: pct >= 95 ? 'error' : 'warning', title: `${diskName(d.mount)} is ${pct.toFixed(0)}% full`, to: `/nodes/${s.node.id}`, action: 'View storage' })
        }
        const mem = percentOf(sys.memory.used, sys.memory.total)
        if (mem >= 90) out.push({ ...base, level: 'warning', title: `Memory at ${mem.toFixed(0)}%`, to: `/nodes/${s.node.id}`, action: 'View dashboard' })
        const hot = sys.temperatures.find((t) => t.celsius >= 80)
        if (hot) out.push({ ...base, level: 'warning', title: `${hot.label} at ${hot.celsius.toFixed(0)}°C`, to: `/nodes/${s.node.id}`, action: 'View dashboard' })
      }
      for (const c of s.containers ?? []) {
        const h = containerHealth(c)
        if (h === 'failed') out.push({ ...base, level: 'error', title: `${c.name} crashed (${exitCode(c) != null ? `exit code ${exitCode(c)}` : c.state})`, to: `/nodes/${s.node.id}/containers/${c.id}?tab=logs`, action: 'Read logs' })
        if (h === 'unhealthy') out.push({ ...base, level: 'warning', title: `${c.name} is unhealthy`, to: `/nodes/${s.node.id}/containers/${c.id}`, action: 'Inspect' })
      }
    }
    return out.sort((a, b) => (a.level === b.level ? 0 : a.level === 'error' ? -1 : 1))
  })

  return { list, issues, states }
}

/** Stores a snapshot a page fetched itself, so the shared poller can skip that machine. */
export function shareSnapshot(node: NodeEntry, system: Snapshot) {
  const states = useState<Record<string, NodeState>>('fleet', () => ({}))
  const prev = states.value[node.id]
  states.value = {
    ...states.value,
    [node.id]: { containers: null, ...prev, node, system, error: null, seenAt: Date.now(), loading: false },
  }
}

/** Starts the shared poller. Call once, from the layout. */
export function useFleetPoller() {
  const { nodes } = useNodes()
  const { states } = useFleet()
  let timer: ReturnType<typeof setTimeout> | undefined
  let tick = 0
  let stopped = false

  async function pollNode(n: NodeEntry, withContainers: boolean) {
    const prev = states.value[n.id]
    const next: NodeState = prev ? { ...prev, node: n } : { node: n, system: null, containers: null, error: null, seenAt: null, loading: true }
    // A node page polling this machine already keeps its snapshot fresh; don't ask twice.
    const fresh = prev?.seenAt != null && !prev.error && Date.now() - prev.seenAt < 3500
    await Promise.all([
      fresh
        ? Promise.resolve()
        : api<Snapshot>(nodePath(n.id, 'system'))
        .then((s) => {
          next.system = s
          next.error = null
          next.seenAt = Date.now()
        })
        .catch((e) => {
          next.error = apiError(e)
        }),
      withContainers
        ? api<Container[]>(nodePath(n.id, 'containers'))
            .then((c) => (next.containers = c))
            .catch(() => {})
        : Promise.resolve(),
    ])
    next.loading = false
    // Keep a snapshot a node page wrote while this request was in flight.
    const cur = states.value[n.id]
    if (fresh && cur?.seenAt) {
      next.system = cur.system
      next.seenAt = cur.seenAt
    }
    states.value = { ...states.value, [n.id]: next }
  }

  async function loop() {
    if (stopped) return
    if (document.visibilityState === 'visible') {
      await Promise.all(nodes.value.map((n) => pollNode(n, tick % 3 === 0)))
      tick++
    }
    timer = setTimeout(loop, 4000)
  }

  onMounted(loop)
  watch(() => nodes.value.map((n) => n.id).join(), () => {
    tick = 0
    clearTimeout(timer)
    loop()
  })
  onBeforeUnmount(() => {
    stopped = true
    clearTimeout(timer)
  })
}
