
/** Error text from a failed API call, as the hub or node phrased it. */
export function apiError(e: unknown): string {
  const err = e as { data?: { error?: string }; message?: string; statusCode?: number }
  // The hub refuses by role in English; say it in the panel's language.
  const role = err?.statusCode === 403 ? err.data?.error?.match(/^Your role \((\w+)\).*the (\w+) role/) : null
  if (role) return tr('account.forbidden', { need: tr(`account.roles.${role[2]}`) })
  return err?.data?.error ?? err?.message ?? tr('common.requestFailed')
}

/** Calls the hub API. A 401 sends the user to the login page. */
type ApiOptions = { method?: 'GET' | 'POST' | 'PUT' | 'DELETE'; body?: Record<string, unknown> | BodyInit; signal?: AbortSignal; retry?: 0; timeout?: number }

export function api<T>(path: string, opts: ApiOptions = {}): Promise<T> {
  return $fetch<T>(path, {
    ...opts,
    credentials: 'same-origin',
    onResponseError({ response }) {
      if (response.status === 401 && useRoute().path !== '/login') {
        useState('authed').value = false
        navigateTo('/login')
      }
    },
  }) as Promise<T>
}

/** Path to a node's agent API through the hub. */
export function nodePath(node: string, path: string): string {
  return `/api/nodes/${encodeURIComponent(node)}/${path.replace(/^\//, '')}`
}

/** WebSocket URL for a node path, on the same origin as the panel. */
export function nodeWsUrl(node: string, path: string): string {
  const proto = location.protocol === 'https:' ? 'wss:' : 'ws:'
  return `${proto}//${location.host}${nodePath(node, path)}`
}

/** Polls `fn` every `ms` while the component is mounted and the tab is visible. */
export function usePolling<T>(fn: () => Promise<T>, ms: number) {
  const data = ref<T | null>(null) as Ref<T | null>
  const error = ref<string | null>(null)
  const loading = ref(true)
  let timer: ReturnType<typeof setTimeout> | undefined
  let stopped = false

  async function tick() {
    if (stopped) return
    // A manual refresh() must replace the scheduled tick, not start a second polling loop.
    clearTimeout(timer)
    if (document.visibilityState === 'visible') {
      try {
        data.value = await fn()
        error.value = null
      } catch (e) {
        error.value = apiError(e)
      } finally {
        loading.value = false
      }
    }
    if (!stopped) timer = setTimeout(tick, ms)
  }

  onMounted(tick)
  onBeforeUnmount(() => {
    stopped = true
    clearTimeout(timer)
  })
  return { data, error, loading, refresh: tick }
}
