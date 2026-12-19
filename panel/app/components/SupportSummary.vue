<script setup lang="ts">
import { supportSummary } from '~/utils/supportSummary'

const props = defineProps<{ node: string }>()
const { t } = useI18n()
const open = ref(false)
const loading = ref(false)
const unreachable = ref(false)
const preview = ref('')
const revision = ref(0)

watch([open, () => props.node, revision], async ([show, machine], _, cleanup) => {
  preview.value = ''
  unreachable.value = false
  loading.value = show
  if (!show) return
  const controller = new AbortController()
  cleanup(() => controller.abort())
  const options = { signal: AbortSignal.any([controller.signal, AbortSignal.timeout(10000)]) }
  try {
    const info = await api<unknown>(nodePath(machine, 'info'), options)
    if (!controller.signal.aborted) preview.value = supportSummary(info, true)
  } catch {
    // Network/server errors can contain private addresses or raw command output.
    if (!controller.signal.aborted) {
      unreachable.value = true
      preview.value = supportSummary(null, false)
    }
  } finally {
    if (!controller.signal.aborted) loading.value = false
  }
})

function download() {
  if (!preview.value || loading.value) return
  const href = URL.createObjectURL(new Blob([preview.value], { type: 'application/json;charset=utf-8' }))
  const anchor = document.createElement('a')
  anchor.href = href
  anchor.download = 'nexus-diagnostic-summary.json'
  document.body.append(anchor)
  anchor.click()
  anchor.remove()
  // Allow the browser to start the local download before releasing the Blob.
  setTimeout(() => URL.revokeObjectURL(href), 30000)
}
</script>

<template>
  <UModal v-model:open="open" :title="t('supportSummary.button')" :description="t('supportSummary.intro')" :ui="{ content: 'sm:max-w-2xl' }">
    <UTooltip :text="t('supportSummary.title')">
      <UButton icon="i-lucide-file-down" color="neutral" variant="ghost" :aria-label="t('supportSummary.title')">
        <span class="hidden sm:inline">{{ t('supportSummary.button') }}</span>
      </UButton>
    </UTooltip>

    <template #body>
      <div class="space-y-3">
        <p>{{ t('supportSummary.included') }}</p>
        <p class="text-sm text-muted">{{ t('supportSummary.excluded') }}</p>
        <UAlert v-if="unreachable" color="warning" variant="subtle" icon="i-lucide-cloud-off"
          :title="t('supportSummary.unavailable')" :description="t('supportSummary.partial')" />
        <USkeleton v-if="loading" class="h-52 rounded-lg" aria-busy="true" :aria-label="t('common.loading')" />
        <div v-else-if="preview">
          <h3 id="diagnostic-preview" class="mb-1.5 text-sm font-medium">{{ t('supportSummary.preview') }}</h3>
          <pre class="max-h-64 overflow-auto sm:max-h-[30rem] whitespace-pre-wrap [overflow-wrap:anywhere] rounded-lg border border-default bg-elevated/50 p-3 font-mono text-xs leading-relaxed"
            tabindex="0" role="region" aria-labelledby="diagnostic-preview" v-text="preview" />
        </div>
      </div>
    </template>

    <template #footer>
      <div class="flex w-full flex-wrap justify-end gap-2">
        <UButton v-if="unreachable" color="neutral" variant="ghost" :label="t('supportSummary.retry')" @click="revision++" />
        <UButton :disabled="loading || !preview" icon="i-lucide-download" :label="t('supportSummary.download')" @click="download" />
      </div>
    </template>
  </UModal>
</template>
