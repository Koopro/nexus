import type { Container, NodeEntry, Snapshot } from './types'

export interface NodeState {
  node: NodeEntry
  system: Snapshot | null
  containers: Container[] | null
  /** Keep cached rows but mark them unknown if the Docker list fails. */
  containersUnavailable?: boolean
  /** Docker is switched off on this machine on purpose; that is not a problem to report. */
  dockerOff?: boolean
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
  /** What it means and what to do, for the simple view. */
  help: string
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
        out.push({ ...base, level: 'error', help: tr('issues.help.unreachable'), title: tr('issues.unreachable'), to: `/nodes/${s.node.id}`, action: tr('issues.troubleshoot') })
        continue
      }
      const sys = s.system
      if (sys) {
        for (const d of sys.disks) {
          const pct = percentOf(d.total - d.available, d.total)
          if (pct >= 90) out.push({ ...base, level: 'error', help: tr('issues.help.diskFull'), title: tr('issues.diskFull', { disk: diskName(d.mount), pct: formatPercent(Math.floor(pct)) }), to: `/nodes/${s.node.id}`, action: tr('issues.viewStorage') })
        }
        const mem = percentOf(sys.memory.used, sys.memory.total)
        if (mem >= 90) out.push({ ...base, level: 'warning', help: tr('issues.help.memory'), title: tr('issues.memory', { pct: formatPercent(mem) }), to: `/nodes/${s.node.id}`, action: tr('issues.viewDashboard') })
        const hot = sys.temperatures.find((t) => t.celsius >= 80)
        if (hot) out.push({ ...base, level: 'warning', help: tr('issues.help.hot'), title: tr('issues.hot', { label: hot.label, temp: formatNumber(hot.celsius) }), to: `/nodes/${s.node.id}`, action: tr('issues.viewDashboard') })
      }
      for (const c of s.containers ?? []) {
        const h = containerHealth(c)
        if (h === 'failed') out.push({ ...base, level: 'error', help: tr('issues.help.crashed'), title: tr('issues.crashed', { name: c.name, why: exitCode(c) != null ? tr('issues.exitCode', { code: exitCode(c) }) : c.state }), to: `/nodes/${s.node.id}/containers/${c.id}?tab=logs`, action: tr('issues.readLogs') })
        if (h === 'unhealthy') out.push({ ...base, level: 'warning', help: tr('issues.help.unhealthy'), title: tr('issues.unhealthy', { name: c.name }), to: `/nodes/${s.node.id}/containers/${c.id}`, action: tr('issues.inspect') })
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
            .then((c) => {
              next.containers = c
              next.containersUnavailable = false
              next.dockerOff = false
            })
            .catch((e) => {
              next.dockerOff = (e as { statusCode?: number }).statusCode === 403
              next.containersUnavailable = !next.dockerOff
              if (next.dockerOff) next.containers = null
            })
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
      await Promise.all(nodes.value.map((n) => // Ask a machine without Docker only now and then, in case it was switched on.
        pollNode(n, tick % (states.value[n.id]?.dockerOff ? 75 : 3) === 0)))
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
