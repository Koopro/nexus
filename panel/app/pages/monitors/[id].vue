<script setup lang="ts">
const { t } = useI18n()
const route = useRoute()
const toast = useToast()
const { can } = useMe()
const id = computed(() => String(route.params.id))
const { refresh: refreshList } = useMonitors()

const { data: m, error, refresh } = usePolling(() => api<MonitorDetail>(`/api/monitors/${id.value}`), 10000)
const range = ref<'1h' | '24h' | '7d' | '30d'>('24h')
type History = { from: number; to: number; step: number; points: [number, number | null, number, number, number][] }
const history = ref<History | null>(null)
async function loadHistory() {
  history.value = await api<History>(`/api/monitors/${id.value}/history?range=${range.value}`).catch(() => null)
}
watch(range, loadHistory)
// Follow new beats on the chart without a second polling loop.
watch(() => m.value?.last_check, loadHistory, { immediate: true })

// Starts at the first bucket with data, so a new monitor doesn't show a long empty line.
const points = computed(() => {
  const pts = history.value?.points ?? []
  const first = pts.findIndex((p) => p[1] != null || p[2] || p[3] || p[4])
  return first < 0 ? [] : pts.slice(first)
})
const chart = computed(() => {
  const pts = points.value
  // Show the line only where there is data; gaps stay at the previous value so the line doesn't dive to 0.
  let last = 0
  const values = pts.map((p) => (p[1] == null ? last : (last = p[1])))
  return { times: pts.map((p) => p[0]), values }
})
const outageBars = computed(() => points.value.map((p): string | null => (p[3] ? 'down' : p[2] ? 'up' : p[4] ? 'maintenance' : null)))

const editOpen = ref(false)
const notifiers = ref<Notifier[]>([])
async function edit() {
  notifiers.value = await api<Notifier[]>('/api/notifiers').catch(() => [])
  editOpen.value = true
}
async function saved() {
  editOpen.value = false
  await refresh()
  refreshList().catch(() => {})
}
async function togglePause() {
  if (!m.value) return
  try {
    await api(`/api/monitors/${id.value}/pause`, { method: 'POST', body: { paused: !m.value.paused } })
    await refresh()
    refreshList().catch(() => {})
  } catch (e) {
    toast.add({ title: t('uptime.form.saveFailed'), description: apiError(e), color: 'error' })
  }
}
const confirmDelete = ref(false)
async function remove() {
  try {
    await api(`/api/monitors/${id.value}`, { method: 'DELETE' })
    refreshList().catch(() => {})
    navigateTo('/monitors')
  } catch (e) {
    toast.add({ title: t('uptime.deleteFailed'), description: apiError(e), color: 'error' })
  }
}

const fmtTime = (u: number) => new Date(u * 1000).toLocaleString(intlLocale(), { dateStyle: 'medium', timeStyle: 'short' })
const ranges = ['1h', '24h', '7d', '30d'] as const
</script>

<template>
  <UDashboardPanel id="monitor">
    <template #header>
      <UDashboardNavbar :title="m?.name ?? t('uptime.title')">
        <template #leading>
          <UDashboardSidebarCollapse />
          <UButton to="/monitors" icon="i-lucide-arrow-left" color="neutral" variant="ghost" :aria-label="t('common.back')" />
        </template>
        <template v-if="m" #right>
          <UButton color="neutral" variant="ghost" :icon="m.paused ? 'i-lucide-play' : 'i-lucide-pause'" :label="m.paused ? t('uptime.resume') : t('uptime.pause')" @click="togglePause" />
          <UButton color="neutral" variant="outline" icon="i-lucide-pencil" :label="t('common.edit')" @click="edit" />
          <template v-if="confirmDelete">
            <UButton color="error" :label="t('common.delete')" @click="remove" />
            <UButton color="neutral" variant="ghost" :label="t('common.keep')" @click="confirmDelete = false" />
          </template>
          <UButton v-else color="neutral" variant="ghost" icon="i-lucide-trash-2" :aria-label="t('common.delete')" @click="confirmDelete = true" />
        </template>
      </UDashboardNavbar>
    </template>

    <template #body>
      <div class="mx-auto w-full max-w-5xl space-y-8 py-2">
        <UAlert v-if="error && !m" color="error" variant="subtle" icon="i-lucide-circle-x" :title="t('uptime.loadFailed')" :description="error" />
        <template v-if="m">
          <section>
            <div class="flex items-center gap-2.5">
              <StatusDot :status="statusTone(m.status)" :live="m.status === 'up'" />
              <h2 class="text-2xl font-semibold tracking-tight">{{ t(`uptime.statusHeadline.${m.status}`) }}</h2>
            </div>
            <p class="mt-1 flex items-center gap-1.5 text-muted">
              <UIcon :name="typeIcon(m.kind)" class="size-4" />
              <span class="truncate font-mono text-sm">{{ monitorTarget(m) }}</span>
              <span class="text-dimmed">· {{ t('uptime.every', { n: m.interval }) }}</span>
            </p>
            <p v-if="m.message" class="mt-2 text-sm" :class="m.status === 'down' ? 'text-error' : 'text-muted'">
              {{ m.message }}
              <span v-if="m.status === 'down' && m.down_since" class="text-muted"> · {{ t('uptime.downFor', { d: formatUptime(Date.now() / 1000 - m.down_since) }) }}</span>
            </p>
            <UAlert
              v-for="w in m.maintenance"
              :key="w.title"
              class="mt-3"
              color="info"
              variant="subtle"
              icon="i-lucide-wrench"
              :title="w.title"
              :description="[w.notify_only ? t('uptime.maintenance.notificationsOnly') : '', w.ends_at ? t('uptime.maintenance.until', { time: fmtTime(w.ends_at) }) : ''].filter(Boolean).join(' · ') || undefined"
            />
            <UAlert
              v-if="m.cert_days != null && m.cert_expiry_days && m.cert_days <= m.cert_expiry_days"
              class="mt-3"
              color="warning"
              variant="subtle"
              icon="i-lucide-shield-alert"
              :title="t('uptime.certDays', { n: m.cert_days })"
            />
          </section>

          <section class="grid grid-cols-2 gap-px overflow-hidden rounded-xl border border-default bg-(--ui-border) sm:grid-cols-4">
            <div v-for="s in [
              { label: t('uptime.responseTime'), value: formatMs(m.ms) },
              { label: t('uptime.avg24h'), value: formatMs(m.avg_ms_24h) },
              { label: t('uptime.uptime24h'), value: formatUptimePct(m.uptime_24h) },
              { label: t('uptime.uptime30d'), value: formatUptimePct(m.uptime_30d) },
            ]" :key="s.label" class="bg-default px-4 py-3">
              <p class="text-xs text-muted">{{ s.label }}</p>
              <p class="num mt-0.5 text-xl font-semibold">{{ s.value }}</p>
            </div>
          </section>

          <JellyfinPlaybackCard
            v-if="can('admin') && m.jellyfin_playback && m.id === id"
            :key="id"
            :monitor-id="id"
            :paused="!!m.paused"
          />

          <section>
            <div class="flex items-center justify-between gap-4">
              <h2 class="font-semibold">{{ t('uptime.responseTime') }}</h2>
              <UFieldGroup size="sm">
                <UButton v-for="r in ranges" :key="r" :label="r" color="neutral" :variant="range === r ? 'solid' : 'outline'" @click="range = r" />
              </UFieldGroup>
            </div>
            <TimeChart class="mt-3" :times="chart.times" :series="[{ label: t('uptime.responseTime'), values: chart.values, color: 'var(--color-emerald-500)' }]" :format="(v: number) => formatMs(Math.round(v))" :height="160" />
            <UptimeBars v-if="outageBars.length" class="mt-2" :beats="outageBars.map((b) => b ?? 'unknown')" :slots="outageBars.length || 1" height="h-2" />
          </section>

          <section>
            <h2 class="font-semibold">{{ t('uptime.events') }}</h2>
            <ul v-if="m.events?.length" class="mt-3 divide-y divide-default rounded-xl border border-default">
              <li v-for="(e, i) in m.events" :key="i" class="flex items-center gap-3 px-4 py-2.5 text-sm">
                <UBadge :color="e.status === 'up' ? 'success' : 'error'" variant="subtle" size="sm" class="w-16 justify-center">{{ t(`uptime.status.${e.status}`) }}</UBadge>
                <span class="min-w-0 flex-1 truncate">{{ e.message }}</span>
                <span class="shrink-0 text-xs text-muted">{{ fmtTime(e.time) }}</span>
              </li>
            </ul>
            <p v-else class="mt-3 text-sm text-muted">{{ t('uptime.noEvents') }}</p>
          </section>
        </template>
      </div>

      <UModal v-model:open="editOpen" :title="t('uptime.editMonitor')" :ui="{ content: 'sm:max-w-xl' }">
        <template #body>
          <MonitorForm v-if="m" :monitor="m" :notifiers="notifiers" @saved="saved" @cancel="editOpen = false" />
        </template>
      </UModal>
    </template>
  </UDashboardPanel>
</template>
