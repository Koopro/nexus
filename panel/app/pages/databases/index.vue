<script setup lang="ts">
import { databaseEngine, databaseLinks, databaseState } from '~/utils/databaseInventory'
import { isBrowserPreset, type DatabaseEngine } from '~/utils/databaseTemplates'

const { t } = useI18n()
const { can } = useMe()
const { list } = useFleet()
const { nodes } = useNodes()

const engines: DatabaseEngine[] = ['postgresql', 'mongodb']
const formats = computed(() => [
  { label: t('databases.allTypes'), value: 'all' },
  { label: 'SQL', value: 'postgresql' },
  { label: 'NoSQL', value: 'mongodb' },
])
const format = ref('all')
const q = ref('')
const createOpen = ref(false)
const target = ref<string | undefined>()
const availableNodes = computed(() => list.value.filter(s => !s.loading && !s.error && !s.containersUnavailable && s.containers !== null))
const nodeOptions = computed(() => availableNodes.value.map(({ node }) => ({ label: node.name, value: node.id })))
const hasTarget = computed(() => nodeOptions.value.some(n => n.value === target.value))
const unknownNodes = computed(() => list.value.filter(s => !s.loading && (s.error || s.containersUnavailable)).length)
const loading = computed(() => !nodes.value.length || list.value.some(s => s.loading))
const names = { postgresql: 'PostgreSQL', mongodb: 'MongoDB' }

const rows = computed(() => list.value.flatMap((s) => (s.containers ?? []).flatMap((container) => {
  const engine = databaseEngine(container.image)
  const links = databaseLinks(s.node.id, container)
  if (!engine || !links) return []
  const state = databaseState(container, !s.loading && !s.error && !s.containersUnavailable)
  return [{
    key: `${s.node.id}:${container.id}`,
    name: container.name || names[engine],
    project: container.compose_project,
    node: s.node.name,
    ports: container.ports,
    engine,
    state,
    links,
    browse: s.node.local && isBrowserPreset(container.image) ? `/databases/${container.id}?engine=${engine}` : null,
  }]
})).sort((a, b) => a.node.localeCompare(b.node) || a.name.localeCompare(b.name)))

const running = computed(() => rows.value.filter(r => r.state === 'running').length)
const attention = computed(() => rows.value.length - running.value)
const matches = computed(() => {
  const term = q.value.trim().toLowerCase()
  return rows.value.filter(r => (format.value === 'all' || format.value === r.engine)
    && (!term || [r.name, r.node, r.project, names[r.engine]].some(part => part?.toLowerCase().includes(term))))
})
const colors = { running: 'success', starting: 'warning', unhealthy: 'error', stopped: 'neutral', paused: 'neutral', unknown: 'neutral' } as const

function openCreate() {
  target.value = nodeOptions.value[0]?.value
  createOpen.value = true
}

function create(engine: DatabaseEngine) {
  if (!target.value || !hasTarget.value || !can('operator')) return
  const to = `/nodes/${encodeURIComponent(target.value)}/stacks/new`
  createOpen.value = false
  return navigateTo({ path: to, query: { template: engine, from: 'databases' } })
}
</script>

<template>
  <UDashboardPanel id="databases">
    <template #header>
      <UDashboardNavbar :title="t('databases.title')">
        <template #leading><UDashboardSidebarCollapse /></template>
      </UDashboardNavbar>
    </template>

    <template #body>
      <div class="mx-auto w-full max-w-5xl space-y-6 py-2">
        <section class="flex flex-wrap items-end justify-between gap-3">
          <div class="min-w-0">
            <h1 class="text-2xl font-semibold tracking-tight">{{ t('databases.inventory') }}</h1>
            <p class="mt-1 text-sm text-muted">{{ t('databases.subtitle') }}</p>
          </div>
          <UButton v-if="can('operator')" icon="i-lucide-plus" :label="t('databases.create')" @click="openCreate" />
        </section>

        <div class="grid grid-cols-3 divide-x divide-default rounded-xl border border-default bg-default">
          <div v-for="stat in [{ key: 'total', count: rows.length }, { key: 'running', count: running }, { key: 'notRunning', count: attention }]" :key="stat.key" class="px-3 py-3 sm:px-5 sm:py-4">
            <p class="text-xs leading-tight text-muted sm:text-sm">{{ t(`databases.counts.${stat.key}`) }}</p>
            <p class="num mt-1 text-2xl font-semibold tabular-nums">{{ loading && !rows.length ? '–' : stat.count }}</p>
          </div>
        </div>

        <UAlert v-if="unknownNodes" color="warning" variant="subtle" icon="i-lucide-circle-alert" :title="t('databases.sourcesUnavailable', unknownNodes)" />
        <section class="space-y-3">
          <div class="flex flex-wrap items-center gap-2">
            <UInput v-model="q" icon="i-lucide-search" :aria-label="t('databases.search')" :placeholder="t('databases.searchPlaceholder')" class="min-w-36 flex-1 sm:flex-none" />
            <USelect v-model="format" :items="formats" :aria-label="t('databases.type')" />
          </div>
          <ul v-if="matches.length" class="divide-y divide-default rounded-xl border border-default">
            <li v-for="r in matches" :key="r.key" class="flex flex-wrap items-center gap-3 px-3 py-3 sm:flex-nowrap sm:px-4">
              <div class="grid size-9 shrink-0 place-items-center rounded-lg border border-default bg-elevated text-muted">
                <UIcon name="i-lucide-database" class="size-4.5" />
              </div>
              <div class="min-w-0 flex-1">
                <NuxtLink :to="r.links.container" class="block truncate font-medium hover:text-primary">{{ r.name }}</NuxtLink>
                <p class="truncate text-xs text-muted">{{ names[r.engine] }} · {{ r.node }}<template v-if="r.project"> · {{ r.project }}</template></p>
              </div>
              <UBadge size="sm" :color="colors[r.state]" variant="subtle">{{ t(`databases.status.${r.state}`) }}</UBadge>
              <div class="ml-12 flex min-w-0 flex-wrap items-center gap-2 sm:ml-0 sm:justify-end">
                <span v-if="r.state === 'unknown'" class="text-xs text-muted">{{ t('databases.portsUnknown') }}</span>
                <span v-else-if="r.ports.length" class="break-all text-xs text-warning" :title="r.ports.join(', ')">{{ t('databases.hostPorts') }}: {{ r.ports.join(', ') }}</span>
                <span v-else class="text-xs text-muted">{{ t('databases.noHostPorts') }}</span>
                <UButton v-if="r.browse && can('admin')" :to="r.browse" variant="subtle" color="primary" size="xs" icon="i-lucide-table" :label="t('databaseBrowser.open')" />
                <UButton v-if="r.links.stack" :to="r.links.stack" variant="ghost" color="neutral" size="xs" icon="i-lucide-layers" :label="t('databases.stack')" />
              </div>
            </li>
          </ul>
          <USkeleton v-else-if="loading && !rows.length" class="h-24 rounded-xl" />
          <div v-else class="rounded-xl border border-dashed border-default px-5 py-10 text-center">
            <UIcon name="i-lucide-database" class="size-6 text-dimmed" />
            <p class="mt-2 font-medium">{{ t(rows.length ? 'databases.noResults' : 'databases.empty') }}</p>
            <p v-if="!rows.length" class="mt-1 text-sm text-muted">{{ t('databases.emptyHint') }}</p>
          </div>
        </section>
        <p class="text-xs text-muted">{{ t('databases.statusNote') }}</p>
      </div>

      <UModal v-model:open="createOpen" :title="t('databases.create')" :description="t('databases.chooseMachine')">
        <template #body>
          <div v-if="nodeOptions.length" class="space-y-4">
            <UFormField :label="t('databases.machine')">
              <USelect v-model="target" :items="nodeOptions" class="w-full" />
            </UFormField>
            <div class="flex flex-wrap gap-2">
              <UButton
                v-for="engine in engines"
                :key="engine"
                :label="t(`databases.databaseTemplates.${engine}`)"
                :disabled="!hasTarget"
                variant="outline"
                icon="i-lucide-arrow-up-right"
                @click="create(engine)"
              />
            </div>
          </div>
          <p v-else class="text-sm text-muted">{{ t('databases.noMachines') }}</p>
        </template>
      </UModal>
    </template>
  </UDashboardPanel>
</template>
