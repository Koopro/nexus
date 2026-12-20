<script setup lang="ts">
import type { AppWidget } from '~/composables/useDashboard'
import { HOMEPAGE_SELECTION_LIMIT, homepagePreview, homepageWidgets } from '~/utils/homepageImport'

const open = defineModel<boolean>('open', { default: false })
const props = defineProps<{ existingUrls: string[] }>()
const emit = defineEmits<{ apps: [apps: Partial<AppWidget>[]] }>()
const { t } = useI18n()
const { nodes } = useNodes()
const { can } = useMe()
const node = ref<string | undefined>()
const response = ref<unknown>(null)
const ready = ref(false)
const busy = ref(false)
const failed = ref(false)
const picked = ref(new Set<string>())
const machines = computed(() => nodes.value.map(n => ({ value: n.id, label: n.name })))
const canRead = computed(() => open.value && can('operator') && machines.value.some(n => n.value === node.value))
const preview = computed(() => homepagePreview(response.value, props.existingUrls))
const chosen = computed(() => homepageWidgets(preview.value.items, picked.value))
let generation = 0
let pending: AbortController | undefined

function reset() {
  generation++
  pending?.abort()
  pending = undefined
  ready.value = busy.value = failed.value = false
  response.value = null
  picked.value = new Set()
}
watch([open, node, canRead], reset, { flush: 'sync' })
onBeforeUnmount(reset)

async function load() {
  if (!node.value || !canRead.value || busy.value) return
  reset()
  const request = generation
  pending = new AbortController()
  busy.value = true
  try {
    const data = await api<unknown>(nodePath(node.value, 'dashboard-apps/homepage'), { signal: pending.signal, retry: 0, timeout: 8000 })
    if (request === generation) {
      response.value = data
      ready.value = data !== null && typeof data === 'object' && Array.isArray((data as Record<string, unknown>).items)
      failed.value = !ready.value
    }
  } catch {
    if (request === generation) failed.value = true
  } finally {
    if (request === generation) {
      busy.value = false
      pending = undefined
    }
  }
}

function choose(href: string, value: boolean | 'indeterminate') {
  const next = new Set(picked.value)
  if (value === true) {
    if (next.size >= HOMEPAGE_SELECTION_LIMIT) return
    next.add(href)
  } else next.delete(href)
  picked.value = next
}
function add() {
  if (!canRead.value || !chosen.value.length) return
  emit('apps', chosen.value)
  open.value = false
}
</script>

<template>
  <UModal v-model:open="open" :title="t('homepageImport.title')" :description="t('homepageImport.summary')" :ui="{ content: 'sm:max-w-xl' }">
    <template #body>
      <div class="space-y-4">
        <div class="flex flex-wrap items-end gap-2">
          <UFormField :label="t('homepageImport.machine')" class="min-w-0 flex-1 basis-44">
            <USelect v-model="node" :items="machines" class="w-full" :placeholder="t('homepageImport.chooseMachine')" />
          </UFormField>
          <UButton icon="i-lucide-search" color="neutral" variant="outline" :label="t('homepageImport.read')" :disabled="!canRead" :loading="busy" @click="load" />
        </div>
        <UAlert v-if="failed" color="warning" variant="subtle" icon="i-lucide-circle-alert" :title="t('homepageImport.unavailable')" />
        <template v-if="ready">
          <p v-if="preview.limited" class="text-xs text-muted">{{ t('homepageImport.limited') }}</p>
          <p v-if="!preview.items.length" class="rounded-xl border border-dashed border-default px-4 py-8 text-center text-sm text-muted">{{ t('homepageImport.empty') }}</p>
          <ul v-else class="max-h-72 divide-y divide-default overflow-auto rounded-lg border border-default">
            <li v-for="row in preview.items" :key="row.href" class="p-3">
              <UCheckbox :model-value="picked.has(row.href)" :disabled="picked.size >= HOMEPAGE_SELECTION_LIMIT && !picked.has(row.href)" @update:model-value="choose(row.href, $event)">
                <template #label>
                  <span class="flex flex-wrap items-center gap-x-2 gap-y-1">
                    <span class="[overflow-wrap:anywhere]">{{ row.name }}</span>
                    <UBadge v-if="row.group" color="neutral" variant="subtle" size="sm" class="max-w-full whitespace-normal [overflow-wrap:anywhere]">{{ row.group }}</UBadge>
                  </span>
                </template>
                <template #description>
                  <span class="font-mono text-xs [overflow-wrap:anywhere]">{{ row.href }}</span>
                </template>
              </UCheckbox>
            </li>
          </ul>
        </template>
        <p class="text-xs text-muted">{{ t('homepageImport.noNetwork') }}</p>
      </div>
    </template>
    <template #footer>
      <div class="flex w-full flex-wrap justify-end gap-2">
        <UButton color="neutral" variant="ghost" :label="t('common.cancel')" @click="open = false" />
        <UButton :disabled="!chosen.length || !canRead" icon="i-lucide-plus" :label="t('homepageImport.toDraft', { n: chosen.length })" @click="add" />
      </div>
    </template>
  </UModal>
</template>
