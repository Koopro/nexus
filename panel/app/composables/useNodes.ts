import type { NodeEntry, NodeInfo } from './types'

export function useNodes() {
  const nodes = useState<NodeEntry[]>('nodes', () => [])
  async function refresh() {
    nodes.value = await api<NodeEntry[]>('/api/nodes')
  }
  return { nodes, refresh }
}

/** Node info (name, features) cached per node for the session. */
export function useNodeInfo(node: MaybeRefOrGetter<string>) {
  const cache = useState<Record<string, NodeInfo>>('node-info', () => ({}))
  const info = computed(() => cache.value[toValue(node)] ?? null)
  const error = ref<string | null>(null)
  async function load(force = false) {
    const id = toValue(node)
    if (cache.value[id] && !force) return
    try {
      cache.value = { ...cache.value, [id]: await api<NodeInfo>(nodePath(id, 'info')) }
      error.value = null
    } catch (e) {
      error.value = apiError(e)
    }
  }
  watch(() => toValue(node), () => load(), { immediate: true })
  return { info, error, load }
}
