<script setup lang="ts">
import type { BackupPlan } from '~/composables/useBackups'
import type { VolumeRow } from '~/composables/docker'
import type { Monitor } from '~/composables/useMonitors'
import type { Container } from '~/composables/types'
import { checkUpdateCoverage, PREFLIGHT_LIMIT, updateImpact } from '~/utils/updatePreflight'
import type { UpdateScope } from '~/utils/updatePreflight'

const props = defineProps<{ node: string; scope: UpdateScope | null; enabled: boolean }>()
const emit = defineEmits<{ close: []; confirm: [] }>()
const { t } = useI18n()
const pending = ref(true)
const sources = shallowRef<{ containers: Container[] | null; volumes: VolumeRow[] | null; backups: BackupPlan[] | null; monitors: Monitor[] | null }>({
  containers: null, volumes: null, backups: null, monitors: null,
})
watch([() => props.scope, () => props.node], async ([scope, node], _, onCleanup) => {
  pending.value = true
  sources.value = { containers: null, volumes: null, backups: null, monitors: null }
  if (!scope) return
  const stop = new AbortController()
  const timer = setTimeout(() => stop.abort(), 6500)
  let current = true
  onCleanup(() => { current = false; clearTimeout(timer); stop.abort() })
  const read = <T>(path: string) => api<T[]>(path, { signal: stop.signal }).then(r => Array.isArray(r) ? r : null).catch(() => null)
  const [containers, volumes, backups, monitors] = await Promise.all([
    read<Container>(nodePath(node, 'containers')), read<VolumeRow>(nodePath(node, 'volumes')),
    read<BackupPlan>('/api/backups'), read<Monitor>('/api/monitors'),
  ])
  clearTimeout(timer)
  if (current) {
    sources.value = { containers, volumes, backups, monitors }
    pending.value = false
  }
}, { immediate: true })
const cards = computed(() => {
  const { containers, volumes, backups, monitors } = sources.value
  return props.scope && containers ? updateImpact(containers, props.scope).map(c => ({
    ...c, coverage: checkUpdateCoverage(props.node, c, volumes, backups, monitors),
  })) : []
})
const visibleCards = computed(() => cards.value.slice(0, 16))
</script>

<template>
  <UModal :open="!!scope" :title="t('preflight.title')" :description="t('preflight.intro')" :ui="{ content: 'sm:max-w-2xl', header: 'pr-14' }" @update:open="(o) => !o && emit('close')">
    <template #body>
      <div v-if="scope" class="space-y-4">
        <p v-if="scope.kind === 'stack'" class="text-sm break-all"><strong>{{ t('preflight.stack') }}</strong> · {{ scope.name }}</p>
        <div v-if="scope.kind === 'images'" class="space-y-1">
          <p class="text-sm font-medium">{{ t('preflight.requested') }}</p>
          <p v-for="image in scope.refs.slice(0, 8)" :key="image" class="break-all font-mono text-xs text-muted">{{ image }}</p>
          <p v-if="scope.refs.length > 8" class="text-xs text-muted">{{ t('preflight.more', { count: scope.refs.length - 8 }) }}</p>
        </div>
        <UAlert icon="i-lucide-shield-alert" color="warning" variant="subtle" :title="t('preflight.rollback')" :description="t('preflight.rollbackNote')" />
        <p v-if="pending" role="status" class="text-sm text-muted">{{ t('preflight.loading') }}</p>
        <UAlert v-else-if="!sources.containers" icon="i-lucide-circle-alert" color="warning" variant="subtle" :title="t('preflight.inventoryUnknown')" />
        <p v-else-if="!cards.length" class="text-sm text-muted">{{ t('preflight.noTargets') }}</p>
        <template v-else>
          <h3 class="text-sm font-semibold">{{ t('preflight.targets') }}</h3>
          <article v-for="c in visibleCards" :key="c.id" class="min-w-0 space-y-3 rounded-xl border border-default px-4 py-3">
            <div class="flex flex-wrap items-start justify-between gap-2">
              <div class="min-w-0 space-y-0.5">
                <p class="break-all font-medium">{{ c.name }}</p>
                <p v-if="c.stack" class="break-all text-xs text-muted">{{ t('preflight.stack') }} · {{ c.stack }}</p>
              </div>
              <UBadge color="neutral" variant="subtle" :label="t(c.direct ? (c.running ? 'preflight.running' : 'preflight.stopped') : 'preflight.related')" />
            </div>
            <p class="text-xs text-muted">{{ t('preflight.current') }} <span class="break-all font-mono text-default">{{ c.image }}</span></p>
            <div class="grid gap-3 text-xs sm:grid-cols-2">
              <div class="min-w-0 space-y-1">
                <h4 class="font-medium">{{ t('preflight.volumes') }}</h4>
                <p v-if="!c.coverage.volumesAvailable" class="text-warning">{{ t('preflight.volumesUnknown') }}</p>
                <p v-else-if="!c.coverage.storage.length" class="text-muted">{{ t('preflight.noVolumes') }}</p>
                <div v-for="v in c.coverage.storage" :key="v.name" class="space-y-0.5">
                  <p class="break-all font-mono">{{ v.name }}</p>
                  <p :class="v.last === null ? 'text-warning' : 'text-muted'">
                    {{ v.last === null ? t(`preflight.${v.result}`) : t('preflight.recorded', { at: dateTime(v.last) }) }}
                  </p>
                </div>
                <p v-if="c.coverage.hiddenVolumes" class="text-muted">{{ t('preflight.more', { count: c.coverage.hiddenVolumes }) }}</p>
              </div>
              <div class="min-w-0 space-y-1">
                <h4 class="font-medium">{{ t('preflight.monitors') }}</h4>
                <p v-if="!c.coverage.monitorsAvailable" class="text-warning">{{ t('preflight.monitorsUnknown') }}</p>
                <p v-else-if="!c.coverage.monitors.length" class="text-muted">{{ t('preflight.noMonitors') }}</p>
                <p v-for="m in c.coverage.monitors" :key="m.name" class="break-all text-muted">{{ m.name }} · {{ t(`preflight.status.${m.status}`) }}</p>
                <p v-if="c.coverage.hiddenMonitors" class="text-muted">{{ t('preflight.more', { count: c.coverage.hiddenMonitors }) }}</p>
              </div>
            </div>
          </article>
          <p v-if="cards.length > visibleCards.length" class="text-xs text-warning">{{ t(cards.length === PREFLIGHT_LIMIT ? 'preflight.limited' : 'preflight.more', { count: cards.length - visibleCards.length }) }}</p>
        </template>
        <p class="text-xs text-muted">{{ t('preflight.limits') }}</p>
      </div>
    </template>
    <template #footer>
      <div class="flex w-full flex-wrap justify-end gap-2">
        <UButton color="neutral" variant="ghost" :label="t('common.cancel')" @click="emit('close')" />
        <UButton icon="i-lucide-arrow-up-circle" :label="t('preflight.apply')" :disabled="pending || !enabled" @click="emit('confirm')" />
      </div>
    </template>
  </UModal>
</template>
