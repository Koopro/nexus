<script setup lang="ts">
const { t } = useI18n()
const toast = useToast()
const { plans, refresh, failing, attention, freshness, available } = useBackups()
const { can } = useMe()
const { error, loading, refresh: poll } = usePolling(refresh, 10000)

const list = computed(() => plans.value ?? [])
// Failed first, then running, then by name.
const statusById = computed(() => Object.fromEntries(list.value.map(p => [p.id, freshness(p, available.value)] as const)))
const attentionRank = (p: BackupPlan) => Number(['overdue', 'noSuccess', 'unknown'].includes(statusById.value[p.id] ?? 'off'))
function rowStatus(p: BackupPlan) {
  const status = statusById.value[p.id] ?? 'off'
  if (status === 'off') {
    return { tone: planTone(p), label: p.running ? t('backups.running') : p.last ? t(p.last.ok ? 'backups.ok' : 'backups.failed') : t('backups.never') }
  }
  const tone = status === 'unknown' ? 'idle' : status !== 'current' ? 'warning' : p.last?.ok === false ? 'error' : 'ok'
  return { tone, label: t(`backups.freshness.${status}`) } as const
}
const sorted = computed(() =>
  [...list.value].sort((a, b) => Number(!!b.last && !b.last.ok) - Number(!!a.last && !a.last.ok) || attentionRank(b) - attentionRank(a) || Number(!!b.running) - Number(!!a.running) || a.name.localeCompare(b.name)),
)
const headline = computed(() => {
  if (!plans.value) return t('common.loading')
  if (!list.value.length) return t('backups.headline.none')
  if (failing.value) return t('backups.headline.failing', failing.value)
  if (attention.value) return t('backups.freshness.attention', attention.value)
  if (list.value.some((p) => p.running)) return t('backups.headline.running')
  if (list.value.every((p) => !p.last)) return t('backups.headline.waiting')
  return t('backups.headline.ok')
})
const tone = computed(() => (!plans.value ? 'loading' : failing.value ? 'error' : attention.value ? 'warning' : list.value.length && list.value.every((p) => p.last?.ok) ? 'ok' : 'idle'))

const open = ref(false)
const notifiers = ref<Notifier[]>([])
async function add() {
  notifiers.value = await api<Notifier[]>('/api/notifiers').catch(() => [])
  open.value = true
}
async function saved(p: BackupPlan) {
  open.value = false
  await poll()
  navigateTo(`/backups/${p.id}`)
}

const job = ref<string | null>(null)
const jobOpen = ref(false)
async function runNow(p: BackupPlan) {
  try {
    const r = await api<{ job: string }>(`/api/backups/${p.id}/run`, { method: 'POST' })
    job.value = r.job
    jobOpen.value = true
    await poll()
  } catch (e) {
    toast.add({ title: t('backups.runFailed'), description: apiError(e), color: 'error' })
  }
}
</script>

<template>
  <UDashboardPanel id="backups">
    <template #header>
      <UDashboardNavbar :title="t('backups.title')">
        <template #leading><UDashboardSidebarCollapse /></template>
        <template #right>
          <UButton v-if="can('admin')" icon="i-lucide-plus" :label="t('backups.add')" @click="add" />
        </template>
      </UDashboardNavbar>
    </template>

    <template #body>
      <div class="mx-auto w-full max-w-5xl py-2">
        <section class="flex flex-wrap items-start justify-between gap-3">
          <div>
            <div class="flex items-center gap-2.5">
              <StatusDot :status="tone" :live="true" />
              <h2 class="text-2xl font-semibold tracking-tight">{{ headline }}</h2>
            </div>
            <p v-if="list.length" class="mt-1 text-muted">{{ t('backups.count', list.length) }}</p>
          </div>
          <UButton to="/backups/coverage" color="neutral" variant="outline" icon="i-lucide-shield-check" :label="t('backupCoverage.title')" />
        </section>

        <UAlert v-if="error && !loading" class="mt-5" color="error" variant="subtle" icon="i-lucide-circle-x" :title="t('backups.loadFailed')" :description="error" />

        <ul v-if="list.length" class="mt-6 divide-y divide-default overflow-hidden rounded-xl border border-default">
          <li v-for="p in sorted" :key="p.id" class="flex items-center gap-2 pr-3 transition-colors hover:bg-elevated/50">
            <NuxtLink :to="`/backups/${p.id}`" class="grid min-w-0 flex-1 grid-cols-[auto_minmax(0,1fr)] items-center gap-x-4 gap-y-1 py-3 pl-4 focus-visible:outline-none md:grid-cols-[auto_minmax(0,1fr)_11rem_11rem]">
              <StatusDot :status="rowStatus(p).tone" :label="rowStatus(p).label" />
              <div class="min-w-0">
                <p class="flex items-center gap-1.5 truncate font-medium">
                  {{ p.name }}
                  <UBadge v-if="p.paused" color="neutral" variant="subtle" size="sm">{{ t('backups.paused') }}</UBadge>
                </p>
                <BackupFreshness v-if="p.max_age_hours" :status="statusById[p.id] ?? 'unknown'" :last-success="p.last_success" />
                <p class="flex items-center gap-1 truncate text-xs text-muted">
                  <UIcon :name="destIcon(p.destination.type)" class="size-3 shrink-0" />
                  <span v-if="p.last && !p.last.ok" class="truncate text-error">{{ p.last.error }}</span>
                  <span v-else class="truncate">{{ p.items.map(itemLabel).join(', ') }} → {{ p.target }}</span>
                </p>
              </div>
              <div class="text-sm max-md:hidden">
                <p class="text-xs text-muted">{{ t('backups.lastRun') }}</p>
                <p class="truncate">{{ p.running ? t('backups.running') : p.last ? relativeTime(p.last.finished * 1000) : t('backups.never') }}</p>
              </div>
              <div class="text-sm max-md:hidden">
                <p class="text-xs text-muted">{{ t('backups.nextRun') }}</p>
                <p class="truncate">{{ p.paused ? t('backups.paused') : nextRunText(p.next_run) }}</p>
              </div>
            </NuxtLink>
            <UButton v-if="can('operator')" icon="i-lucide-play" color="neutral" variant="ghost" :aria-label="t('backups.runNow')" :title="t('backups.runNow')" :disabled="!!p.running" @click="runNow(p)" />
          </li>
        </ul>

        <div v-else-if="plans" class="mt-6 rounded-xl border border-dashed border-default px-6 py-12 text-center">
          <UIcon name="i-lucide-archive" class="size-8 text-dimmed" />
          <p class="mt-3 font-medium">{{ t('backups.empty.title') }}</p>
          <p class="mx-auto mt-1 max-w-md text-sm text-muted">{{ t('backups.empty.text') }}</p>
          <UButton v-if="can('admin')" class="mt-4" icon="i-lucide-plus" :label="t('backups.add')" @click="add" />
        </div>
      </div>

      <UModal v-model:open="open" :title="t('backups.add')" :ui="{ content: 'sm:max-w-2xl' }">
        <template #body>
          <BackupForm :notifiers="notifiers" @saved="saved" @cancel="open = false" />
        </template>
      </UModal>
      <JobModal v-model:open="jobOpen" node="local" :job="job" @finished="poll" />
    </template>
  </UDashboardPanel>
</template>
