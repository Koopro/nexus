<script setup lang="ts">
/** SMART, RAID and ZFS state of the drives on the chosen machines. Drives that need a look come first. */
interface HealthItem {
  kind: 'drive' | 'raid' | 'pool'
  id: string
  model: string
  serial: string
  status: 'ok' | 'warning' | 'failing' | 'unknown'
  reasons: { code: string; n: number }[]
  bytes: number
  celsius: number | null
  hours: number | null
  asleep: boolean
}
interface HealthReport { time: number; smart: 'ok' | 'missing' | 'none'; items: HealthItem[] }

const props = defineProps<{ machines: { id: string; name: string }[] }>()
const { t, te } = useI18n()
const reports = ref<Record<string, HealthReport | null>>({})
// Machines read their drives at most every 15 minutes, so one question per visit is enough.
watch(
  () => props.machines.map((m) => m.id).join(),
  () => {
    for (const m of props.machines) {
      if (m.id in reports.value) continue
      api<HealthReport>(nodePath(m.id, 'storage/health'))
        .then((r) => (reports.value[m.id] = r))
        .catch(() => (reports.value[m.id] = null))
    }
  },
  { immediate: true },
)
const loading = computed(() => props.machines.some((m) => !(m.id in reports.value)))
const order = { failing: 0, warning: 1, unknown: 2, ok: 3 }
const rows = computed(() =>
  props.machines
    .flatMap((m) => (reports.value[m.id]?.items ?? []).map((item) => ({ machine: m.name, item })))
    .sort((a, b) => order[a.item.status] - order[b.item.status] || a.machine.localeCompare(b.machine) || a.item.id.localeCompare(b.item.id)),
)
const names = (test: (r: HealthReport | null) => boolean) =>
  props.machines.filter((m) => m.id in reports.value && test(reports.value[m.id]!)).map((m) => m.name).join(', ')
const missing = computed(() => names((r) => r?.smart === 'missing'))
const unreachable = computed(() => names((r) => !r))
const bad = computed(() => rows.value.filter((r) => r.item.status === 'failing').length)
const worn = computed(() => rows.value.filter((r) => r.item.status === 'warning').length)
const known = computed(() => rows.value.some((r) => r.item.status !== 'unknown'))
const headline = computed(() =>
  bad.value ? t('storage.health.failing', bad.value)
  : worn.value ? t('storage.health.warning', worn.value)
  : loading.value ? t('common.loading')
  : known.value ? t('storage.health.ok') : t('storage.health.none'))
const tone = computed(() => (bad.value ? 'error' : worn.value ? 'warning' : loading.value ? 'loading' : known.value ? 'ok' : 'idle'))
const dots = { ok: 'ok', warning: 'warning', failing: 'error', unknown: 'idle' } as const

function reason(r: { code: string; n: number }) {
  const key = `storage.health.reason.${r.code}`
  return te(key) ? t(key, { n: formatNumber(r.n) }, r.n) : r.code
}
function facts(i: HealthItem) {
  return [
    i.model,
    i.bytes ? formatBytes(i.bytes) : '',
    i.celsius != null ? `${i.celsius} °C` : '',
    i.hours != null ? t('storage.health.hours', { when: i.hours < 8760 ? formatDuration(Math.max(1, Math.round(i.hours / 24)) * 86400) : t('storage.health.years', { n: formatNumber(i.hours / 8760, 1) }) }) : '',
    i.asleep ? t(i.model ? 'storage.health.asleep' : 'storage.health.asleepNew') : '',
  ].filter(Boolean).join(' · ')
}
</script>

<template>
  <div class="space-y-4">
    <div class="flex items-center gap-2.5">
      <StatusDot :status="tone" />
      <h3 class="font-semibold">{{ headline }}</h3>
    </div>
    <UAlert v-if="missing" color="neutral" variant="subtle" icon="i-lucide-info" :title="t('storage.health.missing', { names: missing })" :description="t('storage.health.missingHint')" />
    <UAlert v-if="unreachable" color="warning" variant="subtle" icon="i-lucide-circle-alert" :title="t('storage.health.unreachable', { names: unreachable })" />
    <USkeleton v-if="loading && !rows.length" class="h-28 rounded-xl" />
    <ul v-else-if="rows.length" class="divide-y divide-default rounded-xl border border-default">
      <li v-for="{ machine, item } in rows" :key="machine + item.kind + item.id" class="flex items-start gap-3 px-4 py-3">
        <StatusDot :status="dots[item.status]" :label="t(`storage.health.status.${item.status}`)" class="mt-1.5" />
        <div class="min-w-0 flex-1">
          <p class="font-medium"><span class="font-mono text-[13px]">{{ item.id }}</span> <span class="text-sm font-normal text-muted">· {{ machine }}</span></p>
          <p v-if="facts(item)" class="text-sm break-words text-muted">{{ facts(item) }}</p>
          <p v-for="r in item.reasons" :key="r.code" class="text-sm" :class="item.status === 'failing' ? 'text-error' : item.status === 'warning' ? 'text-warning' : 'text-muted'">{{ reason(r) }}</p>
        </div>
        <UBadge v-if="item.status === 'failing' || item.status === 'warning'" size="sm" variant="subtle" :color="item.status === 'failing' ? 'error' : 'warning'" :label="t(`storage.health.status.${item.status}`)" />
      </li>
    </ul>
    <p class="text-xs text-muted">{{ t('storage.health.note') }}</p>
  </div>
</template>
