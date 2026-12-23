<script setup lang="ts">
const { t } = useI18n()
const route = useRoute()
const router = useRouter()
const { monitors, refresh, down } = useMonitors()
const { error, loading, refresh: poll } = usePolling(refresh, 10000)

const tab = computed({
  get: () => String(route.query.tab ?? 'monitors'),
  set: (v) => router.replace({ query: v === 'monitors' ? {} : { tab: v } }),
})
const tabs = computed(() => [
  { label: t('uptime.tabs.monitors'), value: 'monitors', icon: 'i-lucide-activity' },
  { label: t('uptime.tabs.notifications'), value: 'notifications', icon: 'i-lucide-bell' },
  { label: t('cron.tab'), value: 'cron', icon: 'i-lucide-timer' },
  { label: t('uptime.tabs.maintenance'), value: 'maintenance', icon: 'i-lucide-wrench' },
  { label: t('uptime.tabs.pages'), value: 'pages', icon: 'i-lucide-radio-tower' },
])

const toolbar = useTemplateRef<HTMLElement>('toolbar')
useActiveTabInView(toolbar, tab)

const list = computed(() => monitors.value ?? [])
const counts = computed(() => ({
  up: list.value.filter((m) => m.status === 'up').length,
  down: down.value,
  other: list.value.filter((m) => !['up', 'down'].includes(m.status)).length,
}))
const headline = computed(() => {
  if (!monitors.value) return t('common.loading')
  if (!list.value.length) return t('uptime.headline.none')
  if (counts.value.down) return t('uptime.headline.down', counts.value.down)
  if (list.value.some((m) => m.status === 'pending')) return t('uptime.headline.pending')
  return t('uptime.headline.allUp')
})
const tone = computed(() => (!monitors.value ? 'loading' : counts.value.down ? 'error' : list.value.some((m) => m.status === 'pending') ? 'warning' : 'ok'))
// Problems first, then by name.
const order: Record<string, number> = { down: 0, pending: 1, unknown: 2, maintenance: 3, up: 4, paused: 5 }
const sorted = computed(() => [...list.value].sort((a, b) => (order[a.status] ?? 9) - (order[b.status] ?? 9) || a.name.localeCompare(b.name)))

const open = ref(false)
const kuma = ref(false)
const notifiers = ref<Notifier[]>([])
async function add() {
  notifiers.value = await api<Notifier[]>('/api/notifiers').catch(() => [])
  open.value = true
}
async function saved(m: Monitor) {
  open.value = false
  await poll()
  navigateTo(`/monitors/${m.id}`)
}
</script>

<template>
  <UDashboardPanel id="monitors">
    <template #header>
      <UDashboardNavbar :title="t('uptime.title')">
        <template #leading><UDashboardSidebarCollapse /></template>
        <template #right>
          <UButton v-if="tab === 'monitors' && list.length" class="max-sm:hidden" color="neutral" variant="ghost" :label="t('kuma.open')" @click="kuma = true" />
          <UButton v-if="tab === 'monitors'" icon="i-lucide-plus" :label="t('uptime.add')" @click="add" />
        </template>
      </UDashboardNavbar>
      <UDashboardToolbar class="py-0">
        <div ref="toolbar" class="nx-scroll-x min-w-0 flex-1 overflow-x-auto pt-1.5 pb-px">
          <UTabs v-model="tab" :items="tabs" :content="false" variant="link" size="sm" class="w-max min-w-full" />
        </div>
      </UDashboardToolbar>
    </template>

    <template #body>
      <div class="mx-auto w-full max-w-5xl py-2">
        <template v-if="tab === 'monitors'">
          <section>
            <div class="flex items-center gap-2.5">
              <StatusDot :status="tone" :live="true" />
              <h2 class="text-2xl font-semibold tracking-tight">{{ headline }}</h2>
            </div>
            <p v-if="list.length" class="mt-1 text-muted">
              {{ t('uptime.counts', { up: counts.up, total: list.length }) }}
              <template v-if="counts.other"> · {{ t('uptime.countsOther', counts.other) }}</template>
            </p>
          </section>

          <UAlert v-if="error && !loading" class="mt-5" color="error" variant="subtle" icon="i-lucide-circle-x" :title="t('uptime.loadFailed')" :description="error" />

          <ul v-if="list.length" class="mt-6 divide-y divide-default overflow-hidden rounded-xl border border-default">
            <li v-for="m in sorted" :key="m.id">
              <NuxtLink :to="`/monitors/${m.id}`" class="grid grid-cols-[auto_minmax(0,1fr)_auto] items-center gap-x-4 gap-y-2 px-4 py-3 transition-colors hover:bg-elevated/50 focus-visible:bg-elevated/50 focus-visible:outline-none md:grid-cols-[auto_minmax(0,1fr)_14rem_4.5rem_4.5rem]">
                <StatusDot :status="statusTone(m.status)" :label="t(`uptime.status.${m.status}`)" />
                <div class="min-w-0">
                  <p class="flex items-center gap-1.5 truncate font-medium">
                    {{ m.name }}
                    <UBadge v-if="m.maintenance.some(w => w.notify_only)" color="warning" variant="subtle" size="sm" :title="t('uptime.maintenance.notificationsOnly')"><UIcon name="i-lucide-bell-off" :aria-label="t('uptime.maintenance.notificationsOnly')" class="size-3" /></UBadge>
                    <UBadge v-if="m.status === 'maintenance' || m.status === 'paused' || m.status === 'down'" :color="m.status === 'down' ? 'error' : 'neutral'" variant="subtle" size="sm">{{ t(`uptime.status.${m.status}`) }}</UBadge>
                  </p>
                  <p class="flex items-center gap-1 truncate text-xs text-muted">
                    <UIcon :name="typeIcon(m.kind)" class="size-3 shrink-0" />
                    <span class="truncate" :class="m.status === 'down' ? 'text-error' : ''">{{ m.status === 'down' ? m.message : monitorTarget(m) }}</span>
                  </p>
                </div>
                <UptimeBars :beats="m.beats" :slots="40" class="col-span-3 md:col-span-1" :class="m.status === 'paused' ? 'opacity-40 grayscale' : ''" />
                <span class="num text-right text-sm max-md:hidden" :title="t('uptime.uptime24h')">{{ formatUptimePct(m.uptime_24h) }}</span>
                <span class="num text-right text-sm text-muted max-md:hidden" :title="t('uptime.responseTime')">{{ formatMs(m.ms) }}</span>
              </NuxtLink>
            </li>
          </ul>

          <div v-else-if="monitors" class="mt-6 rounded-xl border border-dashed border-default px-6 py-12 text-center">
            <UIcon name="i-lucide-activity" class="size-8 text-dimmed" />
            <p class="mt-3 font-medium">{{ t('uptime.empty.title') }}</p>
            <p class="mx-auto mt-1 max-w-md text-sm text-muted">{{ t('uptime.empty.text') }}</p>
            <div class="mt-4 flex flex-wrap justify-center gap-2">
              <UButton icon="i-lucide-plus" :label="t('uptime.add')" @click="add" />
              <UButton color="neutral" variant="outline" :label="t('kuma.open')" @click="kuma = true" />
            </div>
          </div>
        </template>

        <MonitorCronChecks v-else-if="tab === 'cron'" />
        <MonitorNotifiers v-else-if="tab === 'notifications'" />
        <MonitorMaintenance v-else-if="tab === 'maintenance'" :monitors="list" />
        <MonitorStatusPages v-else-if="tab === 'pages'" :monitors="list" />
      </div>

      <LazyKumaImport v-if="kuma" v-model:open="kuma" :monitors="list" @done="poll" />
      <UModal v-model:open="open" :title="t('uptime.add')" :ui="{ content: 'sm:max-w-xl' }">
        <template #body>
          <MonitorForm :notifiers="notifiers" @saved="saved" @cancel="open = false" />
        </template>
      </UModal>
    </template>
  </UDashboardPanel>
</template>
