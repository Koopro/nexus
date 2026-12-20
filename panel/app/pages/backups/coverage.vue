<script setup lang="ts">
import { backupCoverage, validCoveragePlans, validCoverageVolumes } from '~/utils/backupCoverage'
import type { CoverageRow, CoverageStatus } from '~/utils/backupCoverage'

const { t } = useI18n()
const { nodes } = useNodes()
const node = ref('')
const nodeItems = computed(() => nodes.value.map(n => ({ label: n.name, value: n.id })))
const current = computed(() => nodes.value.find(n => n.id === node.value))
const snapshot = shallowRef<{ rows: CoverageRow[]; checkedAt: number; plansUnavailable: boolean } | null>(null)
const loading = ref(false)
const inventoryUnavailable = ref(false)
const countShown = ref(50)
let request: AbortController | undefined

watch(
  () => nodes.value,
  () => { if (!current.value) node.value = nodes.value[0]?.id ?? '' },
  { immediate: true },
)
function clear() {
  request?.abort()
  request = undefined
  snapshot.value = null
  loading.value = false
  inventoryUnavailable.value = false
  countShown.value = 50
}
watch(node, clear, { flush: 'sync' })
onBeforeUnmount(clear)

const filters = ['noPlan', 'noSuccess', 'unknown', 'confirmed'] as const
const filter = ref<CoverageStatus | 'all'>('all')
const filterOptions = computed(() => ['all', ...filters].map(value => ({ value, label: t(value === 'all' ? 'backupCoverage.all' : `backupCoverage.status.${value}`) })))
const counts = computed(() => {
  const result = { noPlan: 0, noSuccess: 0, unknown: 0, confirmed: 0 }
  for (const r of snapshot.value?.rows ?? []) result[r.status]++
  return result
})
const matching = computed(() => (snapshot.value?.rows ?? []).filter(r => filter.value === 'all' || r.status === filter.value))
const listed = computed(() => matching.value.slice(0, countShown.value))
watch(filter, () => { countShown.value = 50 })

const colors = { noPlan: 'warning', noSuccess: 'warning', unknown: 'neutral', confirmed: 'info' } as const
const icons = { noPlan: 'i-lucide-shield-alert', noSuccess: 'i-lucide-clock', unknown: 'i-lucide-circle-help', confirmed: 'i-lucide-circle-check' } as const

async function inspect() {
  if (!current.value || loading.value) return
  const selected = current.value.id
  clear()
  const controller = new AbortController()
  request = controller
  loading.value = true
  const opts = { signal: controller.signal, retry: 0 as const, timeout: 10000 }
  const [inventory, plans] = await Promise.allSettled([
    api<unknown>(nodePath(selected, 'volumes'), opts),
    api<unknown>('/api/backups', opts),
  ])
  if (request !== controller || controller.signal.aborted) return
  request = undefined
  loading.value = false
  if (inventory.status !== 'fulfilled' || !validCoverageVolumes(inventory.value)) {
    inventoryUnavailable.value = true
    return
  }
  const planList = plans.status === 'fulfilled' && validCoveragePlans(plans.value) ? plans.value : null
  const checkedAt = Date.now()
  snapshot.value = {
    rows: backupCoverage(selected, inventory.value, planList, checkedAt),
    checkedAt,
    plansUnavailable: planList === null,
  }
}
</script>

<template>
  <UDashboardPanel id="backup-coverage">
    <template #header>
      <UDashboardNavbar :title="t('backupCoverage.title')">
        <template #leading><UDashboardSidebarCollapse /></template>
      </UDashboardNavbar>
    </template>

    <template #body>
      <div class="mx-auto w-full max-w-5xl space-y-5 py-2">
        <div>
          <UButton to="/backups" color="neutral" size="sm" variant="link" icon="i-lucide-arrow-left" class="mb-2 px-0" :label="t('backups.title')" />
          <h1 class="text-2xl font-semibold tracking-tight">{{ t('backupCoverage.title') }}</h1>
          <p class="mt-1 max-w-2xl text-sm text-muted">{{ t('backupCoverage.intro') }}</p>
        </div>

        <section class="grid gap-3 rounded-xl border border-default bg-elevated/30 p-4 sm:grid-cols-[minmax(0,18rem)_auto] sm:items-end">
          <UFormField :label="t('backupCoverage.machine')">
            <USelect v-model="node" :items="nodeItems" :disabled="!nodeItems.length" class="w-full" :aria-label="t('backupCoverage.machine')" />
          </UFormField>
          <UButton color="primary" icon="i-lucide-scan" class="w-fit" :loading="loading" :disabled="!current" :label="t(snapshot ? 'backupCoverage.refresh' : 'backupCoverage.inspect')" @click="inspect" />
        </section>

        <UAlert v-if="inventoryUnavailable" color="warning" variant="subtle" icon="i-lucide-circle-help" :title="t('backupCoverage.inventoryUnavailable')" :description="t('backupCoverage.inventoryUnavailableDetail')" />
        <p v-else-if="loading" role="status" class="text-sm text-muted">{{ t('backupCoverage.loading') }}</p>
        <p v-else-if="!snapshot" class="text-sm text-muted">{{ t('backupCoverage.waiting') }}</p>

        <template v-if="snapshot">
          <UAlert color="neutral" variant="subtle" icon="i-lucide-info" :title="t('backupCoverage.notRestore')" :description="t('backupCoverage.notRestoreDetail')" />
          <UAlert v-if="snapshot.plansUnavailable" color="warning" variant="subtle" icon="i-lucide-circle-help" :title="t('backupCoverage.reason.plansUnavailable')" />
          <div class="grid grid-cols-2 gap-2 sm:grid-cols-4" :aria-label="t('backupCoverage.summary')">
            <div v-for="status in filters" :key="status" class="min-w-0 rounded-lg border border-default p-3">
              <p class="flex items-center gap-1.5 text-xs text-muted">
                <UIcon :name="icons[status]" class="size-4 shrink-0" />
                <span>{{ t(`backupCoverage.status.${status}`) }}</span>
              </p>
              <p class="mt-1 text-lg font-semibold tabular-nums">{{ counts[status] }}</p>
            </div>
          </div>

          <section aria-labelledby="coverage-results">
            <div class="mb-3 flex flex-wrap items-end justify-between gap-2">
              <div>
                <h2 id="coverage-results" class="font-semibold">{{ t('backupCoverage.volumes') }}</h2>
                <p class="text-xs text-muted">{{ t('backupCoverage.snapshot', { time: dateTime(snapshot.checkedAt / 1000) }) }}</p>
              </div>
              <USelect v-if="snapshot.rows.length" v-model="filter" :items="filterOptions" :aria-label="t('backupCoverage.filter')" size="sm" />
            </div>
            <p v-if="!matching.length" class="rounded-xl border border-dashed border-default p-4 text-sm text-muted">
              {{ t(snapshot.rows.length ? 'backupCoverage.noMatch' : 'backupCoverage.empty') }}
            </p>
            <ul v-else class="divide-y divide-default rounded-xl border border-default">
              <li v-for="row in listed" :key="row.name" class="grid min-w-0 gap-2 px-3 py-3 sm:grid-cols-[minmax(0,1.5fr)_minmax(0,1fr)_minmax(0,1fr)] sm:items-start">
                <div class="min-w-0">
                  <p class="flex items-start gap-2">
                    <UIcon name="i-lucide-hard-drive" class="mt-0.5 size-4 shrink-0 text-muted" />
                    <span class="break-all font-mono text-sm">{{ row.name }}</span>
                  </p>
                  <p v-if="row.reason && row.reason !== 'plansUnavailable'" class="mt-1 text-xs text-muted">{{ t(`backupCoverage.reason.${row.reason}`) }}</p>
                </div>
                <div>
                  <UBadge :color="colors[row.status]" variant="subtle" :label="t(`backupCoverage.status.${row.status}`)" />
                  <p v-if="row.finished !== null" class="mt-1 text-xs text-muted">{{ dateTime(row.finished) }}</p>
                </div>
                <div v-if="row.plans.length" class="flex min-w-0 flex-col gap-1">
                  <NuxtLink v-for="plan in row.plans.slice(0, 3)" :key="plan.id" :to="`/backups/${plan.id}`" class="break-all text-sm text-primary hover:underline">
                    {{ plan.name }}<span v-if="plan.paused" class="text-xs text-muted"> · {{ t('backups.paused') }}</span>
                  </NuxtLink>
                  <NuxtLink v-if="row.plans.length > 3" to="/backups" class="text-xs text-primary hover:underline">{{ t('backupCoverage.morePlans', { count: row.plans.length - 3 }) }}</NuxtLink>
                </div>
              </li>
            </ul>
            <UButton v-if="listed.length < matching.length" class="mt-3" color="neutral" variant="outline" :label="t('backupCoverage.showMore')" @click="countShown += 50" />
          </section>
        </template>
      </div>
    </template>
  </UDashboardPanel>
</template>
