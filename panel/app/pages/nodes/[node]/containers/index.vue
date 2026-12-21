<script setup lang="ts">
import type { Container } from '~/composables/types'

const route = useRoute()
const node = computed(() => String(route.params.node))
const { nodes } = useNodes()
const entry = computed(() => nodes.value.find((n) => n.id === node.value))
const toast = useToast()
const { t } = useI18n()
const canManage = useCanManage(node)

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
  { label: t('docker.containers.all', { n: counts.value.all }), value: 'all' },
  { label: t('docker.containers.running', { n: counts.value.running }), value: 'running' },
  { label: t('docker.containers.stopped', { n: counts.value.stopped }), value: 'stopped' },
])

async function act(c: Container, action: string) {
  if (pending.value[c.id]) return
  pending.value = { ...pending.value, [c.id]: action }
  try {
    await api(nodePath(node.value, `containers/${c.id}/${action}`), { method: 'POST' })
    await list.refresh()
    toast.add({ title: t(`docker.containers.did.${action}`, { name: c.compose_service ?? c.name }), color: 'success', icon: 'i-lucide-circle-check', duration: 2500 })
  } catch (e) {
    toast.add({ title: t(`docker.containers.failed.${action}`, { name: c.name }), description: apiError(e), color: 'error' })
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
      <NodeShell :node="node">
        <template #right>
          <UButton v-if="canManage" icon="i-lucide-plus" :label="t('docker.containers.new')" :to="`/nodes/${node}/containers/new`" />
        </template>
      </NodeShell>
    </template>

    <template #body>
      <div class="mx-auto w-full max-w-7xl space-y-5">
        <div class="flex flex-wrap items-center gap-3">
          <UInput ref="search" v-model="q" icon="i-lucide-search" :placeholder="t('docker.containers.filter')" :aria-label="t('docker.containers.filter')" class="w-full sm:w-72">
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
          <p class="mt-2 font-medium">{{ counts.all ? t('docker.containers.noMatch') : t('docker.containers.empty') }}</p>
          <p class="text-sm text-muted">{{ counts.all ? t('docker.containers.tryOther') : t('docker.containers.emptyHint') }}</p>
        </div>

        <section v-for="g in groups" :key="g.name" class="overflow-hidden rounded-xl border border-default">
          <header class="flex items-center gap-2 bg-elevated/50 px-4 py-2.5">
            <UIcon :name="g.name ? 'i-lucide-layers' : 'i-lucide-box'" class="size-4 text-muted" />
            <h2 class="text-sm font-medium">{{ g.name || t('docker.containers.standalone') }}</h2>
            <span class="num text-xs text-muted">{{ t('docker.containers.runningOf', { running: g.running, total: g.items.length }) }}</span>
          </header>
          <ul class="divide-y divide-default">
            <li v-for="c in g.items" :key="c.id" class="group flex items-center gap-4 px-4 py-3 transition hover:bg-elevated/30">
              <StatusDot :status="pending[c.id] ? 'loading' : dot(c)" :label="dockerState(c.state)" />
              <NuxtLink :to="`/nodes/${node}/containers/${c.id}`" class="min-w-0 flex-1">
                <p class="truncate font-medium group-hover:text-primary">{{ c.compose_service && g.name ? c.compose_service : c.name }}</p>
                <p class="truncate text-sm" :class="containerHealth(c) === 'failed' ? 'text-error' : 'text-muted'">
                  <template v-if="pending[c.id]">{{ t(`docker.containers.verb.${pending[c.id]}`) }}…</template>
                  <template v-else>{{ dockerStatus(c.status) }}</template>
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
                  :title="t('docker.containers.openPort', { url: portLink(p) })"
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
                    :label="t('docker.containers.readLogs')"
                    :to="`/nodes/${node}/containers/${c.id}?tab=logs`"
                  />
                  <UTooltip v-else :text="t('docker.containers.logs')">
                    <UButton class="nx-reveal" size="sm" color="neutral" variant="ghost" icon="i-lucide-scroll-text" :to="`/nodes/${node}/containers/${c.id}?tab=logs`" :aria-label="t('docker.containers.logsOf', { name: c.name })" />
                  </UTooltip>
                  <UButton size="sm" color="neutral" variant="outline" icon="i-lucide-play" :label="pending[c.id] ? t('docker.containers.starting') : t('docker.containers.start')" :loading="!!pending[c.id]" @click="act(c, 'start')" />
                </template>
                <div v-else class="nx-reveal flex items-center gap-0.5" :data-keep="pending[c.id] ? '' : undefined">
                  <UTooltip :text="t('docker.containers.logs')"><UButton size="sm" color="neutral" variant="ghost" icon="i-lucide-scroll-text" :to="`/nodes/${node}/containers/${c.id}?tab=logs`" :aria-label="t('docker.containers.logsOf', { name: c.name })" /></UTooltip>
                  <UTooltip :text="t('docker.containers.console')"><UButton size="sm" color="neutral" variant="ghost" icon="i-lucide-square-terminal" :to="`/nodes/${node}/containers/${c.id}?tab=console`" :aria-label="t('docker.containers.consoleIn', { name: c.name })" /></UTooltip>
                  <UTooltip :text="t('docker.containers.restart')"><UButton size="sm" color="neutral" variant="ghost" icon="i-lucide-rotate-cw" :loading="pending[c.id] === 'restart'" :disabled="!!pending[c.id]" :aria-label="`${t('docker.containers.restart')} ${c.name}`" @click="act(c, 'restart')" /></UTooltip>
                  <UTooltip :text="t('docker.containers.stop')"><UButton size="sm" color="neutral" variant="ghost" icon="i-lucide-square" :loading="pending[c.id] === 'stop'" :disabled="!!pending[c.id]" :aria-label="`${t('docker.containers.stop')} ${c.name}`" @click="act(c, 'stop')" /></UTooltip>
                </div>
              </div>
            </li>
          </ul>
        </section>
      </div>
    </template>
  </UDashboardPanel>
</template>
