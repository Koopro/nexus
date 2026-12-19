<script setup lang="ts">
import type { UpdateEntry } from '~/composables/autoupdate'
import type { AlertsOverview } from '~/composables/useAlerts'
import type { BackupPlan } from '~/composables/useBackups'
import type { TimelineFilter, TimelineHours, TimelineSource } from '~/utils/machineTimeline'
import { TIMELINE_LIMIT, TIMELINE_SOURCES, timelineRows, visibleTimeline } from '~/utils/machineTimeline'

const route = useRoute()
const node = computed(() => String(route.params.node))
const { t, locale } = useI18n()
const hours = ref<TimelineHours>(24)
const filter = ref<TimelineFilter>('all')
const zone = ref<'local' | 'utc'>('local')
const revision = ref(0)
const clock = ref(0)
const histories = shallowRef<Parameters<typeof timelineRows>[1]>({})
const loading = ref(true)
const unavailable = ref<TimelineSource[]>([])

function historyArray<T>(value: T[]): T[] {
  if (!Array.isArray(value)) throw new Error('Unrecognized history')
  return value
}

// Fetch exactly the three existing read views, only when opening a machine or refreshing.
// Never request audit; maintain no new polling, cache or background collector.
onMounted(() => watch([node, revision], async ([machine], _, cleanup) => {
  const controller = new AbortController()
  cleanup(() => controller.abort())
  const options = { signal: AbortSignal.any([controller.signal, AbortSignal.timeout(10000)]) }
  loading.value = true
  histories.value = {}
  unavailable.value = []
  const [incidents, updates, backups] = await Promise.allSettled([
    api<AlertsOverview>('/api/alerts', options).then(res => historyArray(res.events)),
    api<{ entries: UpdateEntry[] }>(nodePath(machine, 'autoupdate/history'), options).then(res => historyArray(res.entries)),
    api<BackupPlan[]>('/api/backups', options).then(res => historyArray(res)),
  ])
  if (controller.signal.aborted) return
  clock.value = Math.floor(Date.now() / 1000)
  histories.value = {
    incidents: incidents.status === 'fulfilled' ? incidents.value : undefined,
    updates: updates.status === 'fulfilled' ? updates.value : undefined,
    backups: backups.status === 'fulfilled' ? backups.value : undefined,
  }
  unavailable.value = TIMELINE_SOURCES.filter((_, i) => [incidents, updates, backups][i]?.status === 'rejected')
  loading.value = false
}, { immediate: true }))

const allRows = computed(() => timelineRows(node.value, histories.value))
const result = computed(() => visibleTimeline(allRows.value, clock.value, hours.value, filter.value))
const future = computed(() => allRows.value.some(row => Number.isSafeInteger(row.t) && row.t > clock.value))
const formatter = computed(() => new Intl.DateTimeFormat(locale.value, {
  day: '2-digit', month: 'short', year: 'numeric',
  hour: '2-digit', minute: '2-digit', second: '2-digit',
  ...(zone.value === 'utc' ? { timeZone: 'UTC' } : {}),
}))
function timestamp(unix: number) {
  return formatter.value.format(new Date(unix * 1000))
}
const sourceItems = computed(() => (['all', ...TIMELINE_SOURCES] as const)
  .map(value => ({ value, label: t(`machineTimeline.sources.${value}`) })))
const hourItems = computed(() => ([24, 168] as const)
  .map(value => ({ value, label: t(value === 24 ? 'machineTimeline.day' : 'machineTimeline.week') })))
const zoneItems = computed(() => (['local', 'utc'] as const)
  .map(value => ({ value, label: t(`machineTimeline.zone.${value}`) })))
const sourceIcons: Record<TimelineSource, string> = {
  incidents: 'i-lucide-activity', updates: 'i-lucide-package-check', backups: 'i-lucide-archive',
}
</script>

<template>
  <UDashboardPanel :id="`timeline-${node}`">
    <template #header><NodeShell :node="node" /></template>
    <template #body>
      <section class="mx-auto w-full max-w-5xl space-y-5 py-2">
        <header class="flex flex-wrap items-start justify-between gap-3">
          <div class="space-y-1">
            <h1 class="text-2xl font-semibold tracking-tight">{{ t('machineTimeline.title') }}</h1>
            <p class="text-sm text-muted">{{ t('machineTimeline.intro') }}</p>
          </div>
          <UButton icon="i-lucide-refresh-cw" color="neutral" variant="outline" :loading="loading" :label="t('machineTimeline.refresh')" @click="revision++" />
        </header>

        <div class="grid grid-cols-2 gap-3 rounded-xl border border-default bg-elevated/30 p-3 sm:grid-cols-3">
          <UFormField :label="t('machineTimeline.period')"><USelect v-model="hours" :items="hourItems" class="w-full" /></UFormField>
          <UFormField :label="t('machineTimeline.kind')"><USelect v-model="filter" :items="sourceItems" class="w-full" /></UFormField>
          <UFormField :label="t('machineTimeline.zoneLabel')" class="col-span-2 sm:col-span-1"><USelect v-model="zone" :items="zoneItems" class="w-full" /></UFormField>
        </div>

        <UAlert v-if="unavailable.length" icon="i-lucide-circle-alert" color="warning" variant="subtle"
          :title="t('machineTimeline.incomplete')"
          :description="t('machineTimeline.missing', { sources: unavailable.map(s => t(`machineTimeline.sources.${s}`)).join(', ') })" />
        <p v-if="future" class="text-sm text-muted">{{ t('machineTimeline.future') }}</p>
        <p v-if="result.capped" class="text-sm text-muted">{{ t('machineTimeline.capped', { n: TIMELINE_LIMIT }) }}</p>

        <div v-if="loading" class="space-y-2" :aria-label="t('common.loading')" aria-busy="true">
          <USkeleton v-for="i in 3" :key="i" class="h-16 rounded-lg" />
        </div>
        <ol v-else-if="result.entries.length" :aria-label="t('machineTimeline.title')" class="divide-y divide-default rounded-xl border border-default bg-default">
          <li v-for="row in result.entries" :key="row.key">
            <NuxtLink :to="row.link" class="grid grid-cols-[auto_minmax(0,1fr)_auto] items-center gap-x-3 gap-y-1 rounded-lg px-3 py-3 hover:bg-elevated/50 focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-primary sm:grid-cols-[auto_minmax(0,1fr)_auto_auto] sm:px-4">
              <span class="row-span-2 flex size-9 items-center justify-center rounded-full bg-elevated sm:row-span-1"
                :class="{ 'text-success': row.tone === 'success', 'text-warning': row.tone === 'warning', 'text-error': row.tone === 'error' }">
                <UIcon :name="sourceIcons[row.source]" class="size-4" aria-hidden="true" />
              </span>
              <span class="min-w-0">
                <span class="block text-xs font-medium text-muted">{{ t(`machineTimeline.sources.${row.source}`) }}</span>
                <span class="block break-words text-sm font-semibold">{{ t(row.titleKey, { subject: row.subject }) }}</span>
                <span v-if="row.subject && row.source !== 'incidents'" class="block break-words text-sm text-muted">{{ row.subject }}</span>
              </span>
              <time class="col-start-2 text-xs tabular-nums text-muted sm:col-start-3 sm:row-start-1 sm:text-right"
                :datetime="new Date(row.t * 1000).toISOString()">{{ timestamp(row.t) }}{{ zone === 'utc' ? ' UTC' : '' }}</time>
              <UIcon name="i-lucide-chevron-right" aria-hidden="true" class="col-start-3 row-start-1 size-4 text-muted sm:col-start-4" />
            </NuxtLink>
          </li>
        </ol>
        <div v-else class="rounded-xl border border-dashed border-default px-5 py-9 text-center">
          <UIcon name="i-lucide-history" class="size-6 text-muted" aria-hidden="true" />
          <h2 class="mt-2 text-sm font-medium">{{ t(unavailable.length ? 'machineTimeline.noLoadedEvents' : 'machineTimeline.empty') }}</h2>
          <p v-if="!unavailable.length" class="mt-1 text-sm text-muted">{{ t('machineTimeline.emptyTip') }}</p>
        </div>

        <footer class="space-y-1 text-xs leading-relaxed text-muted">
          <p>{{ t('machineTimeline.order') }}</p>
          <p>{{ t('machineTimeline.coverage') }}</p>
        </footer>
      </section>
    </template>
  </UDashboardPanel>
</template>
