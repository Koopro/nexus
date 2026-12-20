<script setup lang="ts">
import type { DockerUsage } from '~/composables/docker'
import { diskCapacity, dockerStorageBytes } from '~/utils/storage'
import { MAX_TREND_DISKS, observedStorageTrend, updateStorageTrend } from '~/utils/storageTrend'
import type { StorageTrendState } from '~/utils/storageTrend'

const { t } = useI18n()
const { list } = useFleet()
const { nodes } = useNodes()

const normalView = ref<'mounts' | 'docker'>('mounts')
const machine = ref('all')
const attentionOnly = ref(false)

const machineItems = computed(() => [
  { label: t('storage.allMachines'), value: 'all' },
  ...nodes.value.map(n => ({ label: n.name, value: 'node:' + n.id })),
])
watch(machineItems, (items) => {
  if (!items.some(n => n.value === machine.value)) machine.value = 'all'
})
const selectedFleet = computed(() => list.value.filter(s => machine.value === 'all' || machine.value === 'node:' + s.node.id))
const nodeUnknown = computed(() => selectedFleet.value.filter(s => !s.loading && (s.error || !s.system)).length)
const loading = computed(() => !nodes.value.length || selectedFleet.value.some(s => s.loading))
const allDisks = computed(() => selectedFleet.value.flatMap(s => {
  if (s.loading || s.error || !s.system) return []
  return s.system.disks.flatMap((disk) => {
    const capacity = diskCapacity(disk)
    return capacity ? [{ key: JSON.stringify([s.node.id, disk.mount, disk.name]), node: s.node, disk, ...capacity }] : []
  })
}).sort((a, b) => b.percent - a.percent || a.node.name.localeCompare(b.node.name) || a.disk.mount.localeCompare(b.disk.mount)))
const trendEnabled = ref(false)
const trendState = shallowRef<StorageTrendState>(new Map())
const tabVisible = ref(true)
function updateTabVisibility() {
  tabVisible.value = document.visibilityState === 'visible'
}
onMounted(() => {
  updateTabVisibility()
  document.addEventListener('visibilitychange', updateTabVisibility)
})
onBeforeUnmount(() => document.removeEventListener('visibilitychange', updateTabVisibility))
watch([trendEnabled, tabVisible, normalView, selectedFleet], ([enabled, shown, view, machines]) => {
  trendState.value = enabled && shown && view === 'mounts'
    ? updateStorageTrend(trendState.value, machines.flatMap(s => !s.loading && !s.error && s.system && s.seenAt !== null ? [{
      id: s.node.id, timestamp: s.system.timestamp, uptime: s.system.uptime_secs, observedAt: s.seenAt, disks: s.system.disks,
    }] : []), Date.now())
    : new Map()
}, { flush: 'sync' })
const visible = computed(() => allDisks.value.filter(d => !attentionOnly.value || d.level !== 'normal').map(d => ({
  ...d, trend: trendEnabled.value ? observedStorageTrend(trendState.value, d.node.id, d.disk) : null,
})))
const critical = computed(() => allDisks.value.filter(d => d.level === 'critical').length)
const warning = computed(() => allDisks.value.filter(d => d.level === 'warning').length)

const readyNodes = computed(() => list.value
  .filter(s => !s.loading && !!s.system && !s.error && s.containers !== null && !s.containersUnavailable)
  .map(s => ({ label: s.node.name, value: s.node.id })))
const dockerNode = ref<string | undefined>()
const measureResult = ref<{ node: string; at: number; data: DockerUsage } | null>(null)
const measureBusy = ref(false)
const measureError = ref('')
const eligible = computed(() => readyNodes.value.some(n => n.value === dockerNode.value))
let requestId = 0

watch(readyNodes, (items) => {
  if (!dockerNode.value) dockerNode.value = items[0]?.value
}, { immediate: true })
watch(dockerNode, () => {
  requestId++
  measureBusy.value = false
  measureError.value = ''
  measureResult.value = null
}, { flush: 'sync' })
onBeforeUnmount(() => { requestId++ })

async function measure() {
  const node = dockerNode.value
  if (!node || !eligible.value || measureBusy.value) return
  const seq = ++requestId
  measureBusy.value = true
  measureError.value = ''
  try {
    const data = await api<DockerUsage>(nodePath(node, 'docker/usage'))
    if (seq === requestId) measureResult.value = { node, at: Date.now(), data }
  } catch (e) {
    if (seq === requestId) {
      measureError.value = apiError(e)
      measureResult.value = null
    }
  } finally {
    if (seq === requestId) measureBusy.value = false
  }
}

const parts = ['images', 'containers', 'volumes', 'build_cache'] as const
const colors = { normal: 'neutral', warning: 'warning', critical: 'error' } as const
const barColors = { normal: 'bg-inverted/65', warning: 'bg-warning', critical: 'bg-error' } as const
</script>

<template>
  <UDashboardPanel id="storage">
    <template #header>
      <UDashboardNavbar :title="t('storage.title')">
        <template #leading><UDashboardSidebarCollapse /></template>
      </UDashboardNavbar>
    </template>

    <template #body>
      <div class="mx-auto w-full max-w-5xl min-w-0 space-y-5 py-2">
        <section>
          <h1 class="text-2xl font-semibold tracking-tight sm:text-3xl">{{ t('storage.overview') }}</h1>
          <p class="mt-1 text-sm text-muted sm:text-base">{{ t('storage.subtitle') }}</p>
        </section>

        <div class="flex flex-wrap items-center justify-between gap-2">
          <div class="inline-flex items-center gap-1 rounded-lg border border-default bg-elevated/50 p-1" :aria-label="t('storage.views')">
            <UButton size="sm" color="neutral" :variant="normalView === 'mounts' ? 'subtle' : 'ghost'" :aria-pressed="normalView === 'mounts'" :label="t('storage.mounts')" @click="normalView = 'mounts'" />
            <UButton size="sm" color="neutral" :variant="normalView === 'docker' ? 'subtle' : 'ghost'" :aria-pressed="normalView === 'docker'" :label="t('storage.docker')" @click="normalView = 'docker'" />
          </div>
          <UButton to="/backups" size="sm" variant="ghost" color="neutral" icon="i-lucide-archive" :label="t('storage.backupTargets')" />
        </div>

        <template v-if="normalView === 'mounts'">
          <div class="grid grid-cols-3 divide-x divide-default rounded-xl border border-default">
            <div v-for="stat in [{key:'count', count:allDisks.length}, {key:'warning',count:warning}, {key:'critical',count:critical}]" :key="stat.key" class="px-3 py-3 sm:px-5 sm:py-4">
              <p class="text-xs text-muted sm:text-sm">{{ t(`storage.stats.${stat.key}`) }}</p>
              <p class="num mt-1 text-2xl font-semibold tabular-nums" :class="stat.count && stat.key==='critical' ? 'text-error' : stat.count && stat.key==='warning' ? 'text-warning' : ''">
                {{ !allDisks.length && (loading || nodeUnknown) ? '–' : stat.count }}
              </p>
            </div>
          </div>

          <div class="flex flex-wrap items-center justify-between gap-3">
            <USelect v-model="machine" :items="machineItems" :aria-label="t('storage.machineFilter')" />
            <USwitch v-model="attentionOnly" :label="t('storage.onlyAttention')" />
          </div>

          <div class="flex flex-wrap items-start justify-between gap-3 rounded-xl border border-default bg-elevated/30 px-4 py-3">
            <div class="min-w-0 flex-1 basis-52">
              <div class="flex items-center gap-2 font-medium">
                <UIcon name="i-lucide-chart-no-axes-combined" class="size-4 shrink-0 text-muted" />
                <p>{{ t('storageTrend.title') }}</p>
              </div>
              <p class="mt-1 text-xs text-muted">{{ t('storageTrend.description') }}</p>
              <p v-if="trendEnabled && allDisks.length > MAX_TREND_DISKS" class="mt-1 text-xs text-muted">{{ t('storageTrend.limit', { n: MAX_TREND_DISKS }) }}</p>
            </div>
            <USwitch v-model="trendEnabled" :label="t('storageTrend.observe')" />
          </div>

          <UAlert v-if="nodeUnknown" color="warning" variant="subtle" icon="i-lucide-circle-alert" :title="t('storage.unavailableCount', nodeUnknown)" />
          <USkeleton v-if="loading && !allDisks.length" class="h-28 rounded-xl" />
          <ul v-else-if="visible.length" class="divide-y divide-default rounded-xl border border-default">
            <li v-for="entry in visible" :key="entry.key" class="grid grid-cols-[auto_minmax(0,1fr)_auto] items-center gap-x-3 gap-y-2 px-3 py-3 sm:grid-cols-[auto_minmax(0,1fr)_minmax(12rem,1fr)_6rem] sm:gap-x-5 sm:px-4">
              <div class="grid size-9 shrink-0 place-items-center rounded-lg border border-default bg-elevated text-muted">
                <UIcon name="i-lucide-hard-drive" class="size-4.5" />
              </div>
              <div class="min-w-0">
                <NuxtLink :to="`/nodes/${encodeURIComponent(entry.node.id)}`" class="block truncate font-medium hover:text-primary" :title="entry.disk.mount">{{ diskName(entry.disk.mount) }}</NuxtLink>
                <p class="truncate text-xs text-muted">{{ entry.node.name }}<template v-if="entry.disk.fs"> · {{ entry.disk.fs }}</template></p>
                <p v-if="trendEnabled" class="mt-1 flex items-start gap-1 text-xs" :class="entry.trend?.direction === 'growing' ? 'text-warning' : 'text-muted'">
                  <UIcon v-if="entry.trend?.direction === 'growing'" name="i-lucide-trending-up" class="size-3.5 shrink-0" />
                  <UIcon v-else-if="entry.trend?.direction === 'shrinking'" name="i-lucide-trending-down" class="size-3.5 shrink-0" />
                  <span>{{ entry.disk.removable ? t('storageTrend.removable') : entry.trend ? t(`storageTrend.${entry.trend.direction}`, { bytes: formatBytes(Math.abs(entry.trend.delta)), minutes: entry.trend.minutes }) : t('storageTrend.insufficient') }}</span>
                </p>
              </div>
              <div class="col-span-3 row-start-2 min-w-0 sm:col-span-1 sm:row-start-auto">
                <div class="mb-1.5 flex flex-wrap items-center justify-between gap-1 text-xs text-muted">
                  <span>{{ t('storage.ofTotal', { used: formatBytes(entry.used), total: formatBytes(entry.disk.total) }) }}</span>
                  <span class="font-medium tabular-nums">{{ formatPercent(entry.displayed) }}</span>
                </div>
                <div class="h-1.5 overflow-hidden rounded-full bg-accented/60" role="progressbar" :aria-label="diskName(entry.disk.mount)" :aria-valuenow="entry.displayed" aria-valuemin="0" aria-valuemax="100">
                  <div class="h-full rounded-full" :class="barColors[entry.level]" :style="{ width: `${entry.percent}%` }" />
                </div>
                <p class="mt-1 text-xs text-muted">{{ t('storage.free', { bytes: formatBytes(entry.available) }) }}</p>
              </div>
              <UBadge class="justify-self-end" :color="colors[entry.level]" size="sm" variant="subtle">{{ t(`storage.level.${entry.level}`) }}</UBadge>
            </li>
          </ul>
          <p v-else class="rounded-xl border border-dashed border-default px-4 py-8 text-center text-sm text-muted">
            {{ t(attentionOnly && allDisks.length ? 'storage.noPressure' : 'storage.noMounts') }}
          </p>
          <p class="text-xs text-muted">{{ t('storage.mountNote') }}</p>
        </template>

        <section v-else class="space-y-4 rounded-xl border border-default p-4 sm:p-5">
          <div>
            <h2 class="font-semibold">{{ t('storage.measureTitle') }}</h2>
            <p class="mt-1 text-sm text-muted">{{ t('storage.measureHint') }}</p>
          </div>
          <div v-if="readyNodes.length" class="flex flex-wrap items-center gap-2">
            <USelect v-model="dockerNode" :items="readyNodes" :aria-label="t('storage.machineFilter')" />
            <UButton icon="i-lucide-hard-drive" :label="t('storage.measure')" :loading="measureBusy" :disabled="!eligible" @click="measure" />
          </div>
          <p v-else class="text-sm text-muted">{{ t('storage.noDocker') }}</p>
          <UAlert v-if="measureError" color="warning" variant="subtle" :title="t('storage.measureFailed')" :description="measureError" />
          <template v-if="measureResult && eligible">
            <p class="text-xs text-muted">{{ t('storage.measuredAt', { time: new Date(measureResult.at).toLocaleTimeString(intlLocale(), { hour: '2-digit', minute: '2-digit' }) }) }}</p>
            <dl class="grid gap-2 sm:grid-cols-2">
              <div v-for="key in parts" :key="key" class="rounded-lg border border-default p-3">
                <dt class="text-sm text-muted">{{ t(`storage.parts.${key}`) }}</dt>
                <dd class="mt-1 text-lg font-semibold">{{ formatBytes(dockerStorageBytes(measureResult.data[key].size)) }}</dd>
                <dd class="text-xs text-muted">{{ t('storage.reclaimable', { bytes: formatBytes(dockerStorageBytes(measureResult.data[key].reclaimable)) }) }}</dd>
              </div>
            </dl>
          </template>
        </section>
      </div>
    </template>
  </UDashboardPanel>
</template>
