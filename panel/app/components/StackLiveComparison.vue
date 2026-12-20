<script setup lang="ts">
import { liveComparison, livePlan, type RuntimeSnapshot } from '~/utils/composeLive'

const props = defineProps<{
  node: string
  project: string
  savedCompose: string
  hasEnv: boolean
  eligible: boolean
  sourceAvailable: boolean
}>()
const open = defineModel<boolean>('open', { required: true })
const { t, locale } = useI18n()
const plan = computed(() => props.eligible ? livePlan(props.project, props.savedCompose, props.hasEnv) : null)
const rows = shallowRef<ReturnType<typeof liveComparison>>(null)
const phase = ref<'ready' | 'loading' | 'unavailable' | 'stale'>('loading')
const checkedAt = ref<number | null>(null)
const checkedLabel = computed(() => checkedAt.value === null ? ''
  : new Intl.DateTimeFormat(locale.value, { timeStyle: 'medium' }).format(checkedAt.value))
let request: AbortController | undefined

function clear(next: typeof phase.value) {
  request?.abort()
  request = undefined
  rows.value = null
  checkedAt.value = null
  phase.value = next
}

watch([plan, () => props.node, () => props.project, () => props.sourceAvailable], () => clear('stale'))
onBeforeUnmount(() => clear('stale'))

async function compare() {
  const saved = plan.value
  if (!saved || !props.sourceAvailable) return
  clear('loading')
  const ticket = new AbortController()
  request = ticket
  const project = props.project
  try {
    const snapshot = await api<RuntimeSnapshot>(
      nodePath(props.node, `stacks/${encodeURIComponent(project)}/live-summary`),
      { signal: ticket.signal, retry: 0, timeout: 8000 },
    )
    if (request !== ticket) return
    rows.value = liveComparison(project, saved, snapshot)
    if (!rows.value) {
      phase.value = 'unavailable'
      return
    }
    checkedAt.value = Date.now()
    phase.value = 'ready'
  } catch {
    // Older, unreachable or partial nodes are not a successful empty comparison.
    // Avoid displaying raw errors that could contain host input.
    if (request === ticket) phase.value = 'unavailable'
  }
}

onMounted(compare)
const color = (state: NonNullable<typeof rows.value>[number]['state']) =>
  state === 'matches' ? 'success' : state === 'uncertain' ? 'neutral' : 'warning'
</script>

<template>
  <UModal v-model:open="open" :title="t('composeLive.title')" :description="t('composeLive.description')" :ui="{ content: 'sm:max-w-2xl' }">
    <template #body>
      <div class="space-y-4">
        <UAlert v-if="!sourceAvailable" color="warning" variant="subtle" icon="i-lucide-circle-alert" :title="t('composeLive.unavailable')" :description="t('composeLive.unavailableHint')" />
        <UAlert v-else-if="!plan" color="neutral" variant="subtle" icon="i-lucide-file-question-mark" :title="t('composeLive.unsupported')" :description="t('composeLive.unsupportedHint')" />
        <div v-else-if="phase === 'loading'" class="flex items-center gap-3 text-sm text-muted" role="status">
          <UIcon name="i-lucide-loader-circle" class="size-4 animate-spin" />
          {{ t('composeLive.loading') }}
        </div>
        <UAlert v-else-if="phase === 'unavailable'" color="warning" variant="subtle" icon="i-lucide-circle-alert" :title="t('composeLive.unavailable')" :description="t('composeLive.unavailableHint')" />
        <UAlert v-else-if="phase === 'stale'" color="neutral" variant="subtle" icon="i-lucide-history" :title="t('composeLive.stale')" :description="t('composeLive.staleHint')" />
        <template v-else-if="rows">
          <div class="flex flex-wrap items-baseline justify-between gap-2">
            <h3 class="text-sm font-semibold">{{ t('composeLive.result') }}</h3>
            <span class="text-xs text-muted">{{ t('composeLive.checked', { time: checkedLabel }) }}</span>
          </div>
          <ul class="divide-y divide-default rounded-xl border border-default">
            <li v-for="row in rows" :key="row.service" class="min-w-0 space-y-3 px-3 py-3 sm:px-4">
              <div class="flex flex-wrap items-center justify-between gap-2">
                <h4 class="min-w-0 break-all font-mono text-sm font-medium">{{ row.service }}</h4>
                <UBadge size="sm" :color="color(row.state)" variant="subtle" :label="t(`composeLive.state.${row.state}`)" />
              </div>
              <dl v-if="row.fields.length" class="space-y-2">
                <div v-for="field in row.fields" :key="field.name" class="space-y-2 rounded-lg bg-elevated/45 p-2.5">
                  <dt class="text-xs font-medium text-default">{{ t(`composeLive.field.${field.name}`) }}</dt>
                  <dd class="grid min-w-0 gap-2 text-xs sm:grid-cols-2 sm:gap-4">
                    <div class="min-w-0">
                      <p class="mb-1 text-muted">{{ t('composeLive.saved') }}</p>
                      <p v-for="item in field.saved" :key="item" class="break-all font-mono">{{ item }}</p>
                      <p v-if="!field.saved.length" class="text-dimmed">{{ t('composeLive.none') }}</p>
                    </div>
                    <div class="min-w-0">
                      <p class="mb-1 text-muted">{{ t('composeLive.observed') }}</p>
                      <p v-if="field.observed === null" class="text-dimmed">{{ t('composeLive.fieldUnknown') }}</p>
                      <template v-else>
                        <p v-for="item in field.observed" :key="item" class="break-all font-mono">{{ item }}</p>
                        <p v-if="!field.observed.length" class="text-dimmed">{{ t('composeLive.none') }}</p>
                      </template>
                    </div>
                  </dd>
                </div>
              </dl>
            </li>
          </ul>
        </template>
        <p class="text-xs text-muted">{{ t('composeLive.scope') }}</p>
      </div>
    </template>
    <template #footer>
      <div class="flex w-full flex-wrap justify-end gap-2">
        <UButton type="button" color="neutral" variant="ghost" :label="t('composeLive.close')" @click="open = false" />
        <UButton v-if="plan && sourceAvailable" type="button" icon="i-lucide-refresh-cw" color="neutral" variant="outline" :loading="phase === 'loading'" :label="t('composeLive.refresh')" @click="compare" />
      </div>
    </template>
  </UModal>
</template>
