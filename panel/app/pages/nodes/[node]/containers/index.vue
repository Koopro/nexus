<script setup lang="ts">
import type { Container } from '~/composables/types'

const route = useRoute()
const node = computed(() => String(route.params.node))
const { nodes } = useNodes()
const entry = computed(() => nodes.value.find((n) => n.id === node.value))
const toast = useToast()

const list = usePolling(() => api<Container[]>(nodePath(node.value, 'containers')), 4000)
const q = ref('')
const filter = ref<'all' | 'running' | 'stopped'>('all')
/** Containers with an action in flight, and what is happening to them. */
const pending = ref<Record<string, string>>({})
const search = useTemplateRef('search')

defineShortcuts({ '/': () => search.value?.inputRef?.focus() })

// Host to use for clickable port links.
const host = computed(() => {
  if (!entry.value || entry.value.local || !entry.value.url) return location.hostname
  try {
    return new URL(entry.value.url).hostname
  } catch {
    return location.hostname
  }
})

const filtered = computed(() => {
  const term = q.value.trim().toLowerCase()
  return (list.data.value ?? []).filter((c) => {
    if (filter.value === 'running' && c.state !== 'running') return false
    if (filter.value === 'stopped' && c.state === 'running') return false
    return !term || [c.name, c.image, c.compose_project ?? ''].some((v) => v.toLowerCase().includes(term))
  })
})

const groups = computed(() => {
  const map = new Map<string, Container[]>()
  for (const c of filtered.value) {
    const key = c.compose_project ?? ''
    map.set(key, [...(map.get(key) ?? []), c])
  }
  return [...map.entries()]
    .sort(([a], [b]) => (a === '' ? 1 : b === '' ? -1 : a.localeCompare(b)))
    .map(([name, items]) => ({ name, items, running: items.filter((c) => c.state === 'running').length }))
})
const counts = computed(() => {
  const all = list.data.value ?? []
  const running = all.filter((c) => c.state === 'running').length
  return { all: all.length, running, stopped: all.length - running }
})
const filterItems = computed(() => [
  { label: `All ${counts.value.all}`, value: 'all' },
  { label: `Running ${counts.value.running}`, value: 'running' },
  { label: `Stopped ${counts.value.stopped}`, value: 'stopped' },
])

const verbs: Record<string, string> = { start: 'Starting', stop: 'Stopping', restart: 'Restarting' }
const done: Record<string, string> = { start: 'started', stop: 'stopped', restart: 'restarted' }
async function act(c: Container, action: string) {
  if (pending.value[c.id]) return
  pending.value = { ...pending.value, [c.id]: verbs[action] ?? action }
  try {
    await api(nodePath(node.value, `containers/${c.id}/${action}`), { method: 'POST' })
    await list.refresh()
    toast.add({ title: `${c.compose_service ?? c.name} ${done[action] ?? action}`, color: 'success', icon: 'i-lucide-circle-check', duration: 2500 })
  } catch (e) {
    toast.add({ title: `Couldn't ${action} ${c.name}`, description: apiError(e), color: 'error' })
  } finally {
    const { [c.id]: _, ...rest } = pending.value
    pending.value = rest
  }
}

function dot(c: Container) {
  const h = containerHealth(c)
  return h === 'ok' ? 'ok' : h === 'failed' ? 'error' : h === 'unhealthy' || h === 'paused' ? 'warning' : 'idle'
}
function portLink(p: string) {
  const [pub] = p.split('→')
  return `http://${host.value}:${pub}`
}
</script>

<template>
  <UDashboardPanel :id="`containers-${node}`">
    <template #header>
      <NodeShell :node="node" />
    </template>

    <template #body>
      <div class="mx-auto w-full max-w-7xl space-y-5">
        <div class="flex flex-wrap items-center gap-3">
          <UInput ref="search" v-model="q" icon="i-lucide-search" placeholder="Filter containers" class="w-full sm:w-72">
            <template #trailing><UKbd value="/" /></template>
          </UInput>
          <UTabs v-model="filter" :items="filterItems" :content="false" size="sm" color="neutral" class="w-auto" />
        </div>

        <UAlert v-if="list.error.value" color="error" variant="subtle" icon="i-lucide-circle-alert" :title="list.error.value" />
        <div v-else-if="list.loading.value" class="space-y-2">
          <USkeleton v-for="i in 5" :key="i" class="h-14 rounded-lg" />
        </div>
        <div v-else-if="!groups.length" class="rounded-xl border border-dashed border-default py-16 text-center">
          <UIcon name="i-lucide-box" class="size-6 text-dimmed" />
          <p class="mt-2 font-medium">{{ counts.all ? 'No containers match' : 'No containers on this machine yet' }}</p>
          <p class="text-sm text-muted">{{ counts.all ? 'Try another filter.' : 'Start one with docker run or docker compose up, and it shows up here.' }}</p>
        </div>

        <section v-for="g in groups" :key="g.name" class="overflow-hidden rounded-xl border border-default">
          <header class="flex items-center gap-2 bg-elevated/50 px-4 py-2.5">
            <UIcon :name="g.name ? 'i-lucide-layers' : 'i-lucide-box'" class="size-4 text-muted" />
            <h2 class="text-sm font-medium">{{ g.name || 'Standalone' }}</h2>
            <span class="num text-xs text-muted">{{ g.running }} of {{ g.items.length }} running</span>
          </header>
          <ul class="divide-y divide-default">
            <li v-for="c in g.items" :key="c.id" class="group flex items-center gap-4 px-4 py-3 transition hover:bg-elevated/30">
              <StatusDot :status="pending[c.id] ? 'loading' : dot(c)" :label="c.state" />
              <NuxtLink :to="`/nodes/${node}/containers/${c.id}`" class="min-w-0 flex-1">
                <p class="truncate font-medium group-hover:text-primary">{{ c.compose_service && g.name ? c.compose_service : c.name }}</p>
                <p class="truncate text-sm" :class="containerHealth(c) === 'failed' ? 'text-error' : 'text-muted'">
                  <template v-if="pending[c.id]">{{ pending[c.id] }}…</template>
                  <template v-else>{{ c.status }}</template>
                  <span class="hidden font-mono text-xs text-dimmed md:inline"> · {{ c.image }}</span>
                </p>
              </NuxtLink>
              <div class="hidden shrink-0 gap-1.5 lg:flex">
                <a
                  v-for="p in c.ports.slice(0, 3)"
                  :key="p"
                  :href="portLink(p)"
                  target="_blank"
                  rel="noopener"
                  class="num rounded-md bg-elevated px-2 py-0.5 font-mono text-xs text-muted transition hover:bg-accented hover:text-default"
                  :title="`Open ${portLink(p)}`"
                >{{ p.split('→')[0] }}</a>
              </div>
              <div class="flex shrink-0 items-center gap-0.5">
                <template v-if="c.state !== 'running'">
                  <UButton
                    v-if="containerHealth(c) === 'failed'"
                    size="sm"
                    color="neutral"
                    variant="ghost"
                    icon="i-lucide-scroll-text"
                    label="Read logs"
                    :to="`/nodes/${node}/containers/${c.id}?tab=logs`"
                  />
                  <UTooltip v-else text="Logs">
                    <UButton class="nx-reveal" size="sm" color="neutral" variant="ghost" icon="i-lucide-scroll-text" :to="`/nodes/${node}/containers/${c.id}?tab=logs`" :aria-label="`Logs of ${c.name}`" />
                  </UTooltip>
                  <UButton size="sm" color="neutral" variant="outline" icon="i-lucide-play" :label="pending[c.id] ? 'Starting' : 'Start'" :loading="!!pending[c.id]" @click="act(c, 'start')" />
                </template>
                <div v-else class="nx-reveal flex items-center gap-0.5" :data-keep="pending[c.id] ? '' : undefined">
                  <UTooltip text="Logs"><UButton size="sm" color="neutral" variant="ghost" icon="i-lucide-scroll-text" :to="`/nodes/${node}/containers/${c.id}?tab=logs`" :aria-label="`Logs of ${c.name}`" /></UTooltip>
                  <UTooltip text="Open console"><UButton size="sm" color="neutral" variant="ghost" icon="i-lucide-square-terminal" :to="`/nodes/${node}/containers/${c.id}?tab=console`" :aria-label="`Console in ${c.name}`" /></UTooltip>
                  <UTooltip text="Restart"><UButton size="sm" color="neutral" variant="ghost" icon="i-lucide-rotate-cw" :loading="pending[c.id] === 'Restarting'" :disabled="!!pending[c.id]" :aria-label="`Restart ${c.name}`" @click="act(c, 'restart')" /></UTooltip>
                  <UTooltip text="Stop"><UButton size="sm" color="neutral" variant="ghost" icon="i-lucide-square" :loading="pending[c.id] === 'Stopping'" :disabled="!!pending[c.id]" :aria-label="`Stop ${c.name}`" @click="act(c, 'stop')" /></UTooltip>
                </div>
              </div>
            </li>
          </ul>
        </section>
      </div>
    </template>
  </UDashboardPanel>
</template>
