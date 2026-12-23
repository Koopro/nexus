<script setup lang="ts">
/** Takes monitors over from Uptime Kuma: pick the file, look at the list, add what is wanted. */
import { checkKey, readKuma, type KumaRow } from '~/utils/kumaImport'

const open = defineModel<boolean>('open', { default: false })
const props = defineProps<{ monitors: Monitor[] }>()
const emit = defineEmits<{ done: [] }>()
const { t } = useI18n()
const toast = useToast()
const { nodes } = useNodes()

const pasted = ref('')
const failed = ref(false)
const rows = ref<(KumaRow & { there: boolean })[] | null>(null)
const picked = ref<number[]>([])
const node = ref('local')
const notifiers = ref<Notifier[]>([])
const chosen = ref<string[]>([])
watch(open, async (o) => {
  if (!o) return
  pasted.value = ''
  failed.value = false
  rows.value = null
  notifiers.value = await api<Notifier[]>('/api/notifiers').catch(() => [])
  chosen.value = notifiers.value.filter((n) => n.default_on).map((n) => n.id!)
}, { immediate: true })

function read(source: string) {
  const found = readKuma(source)
  failed.value = !found
  if (!found) return
  const have = new Set(props.monitors.map((m) => checkKey(m as unknown as Record<string, unknown>)))
  rows.value = found.map((r) => ({ ...r, there: !!r.monitor && have.has(checkKey(r.monitor)) }))
  picked.value = rows.value.flatMap((r, i) => (r.monitor && !r.there ? [i] : []))
}
async function file(e: Event) {
  const f = (e.target as HTMLInputElement).files?.[0]
  if (f) read(f.size < 20 * 1024 * 1024 ? await f.text() : '')
}
const usable = computed(() => rows.value?.map((r, i) => ({ ...r, i })).filter((r) => r.monitor) ?? [])
const skipped = computed(() => rows.value?.filter((r) => !r.monitor) ?? [])
const docker = computed(() => usable.value.some((r) => r.kind === 'docker' && picked.value.includes(r.i)))
const nodeItems = computed(() => nodes.value.map((n) => ({ value: n.id, label: n.name })))
const notifierItems = computed(() => notifiers.value.map((n) => ({ value: n.id!, label: n.name })))
function pick(i: number, on: boolean) {
  picked.value = on ? [...picked.value, i] : picked.value.filter((x) => x !== i)
}

const busy = ref(false)
async function add() {
  busy.value = true
  const errors: string[] = []
  let n = 0
  for (const r of usable.value.filter((x) => picked.value.includes(x.i))) {
    const body = { ...r.monitor, notifiers: chosen.value, ...(r.kind === 'docker' ? { node: node.value } : {}) }
    try {
      await api('/api/monitors', { method: 'POST', body })
      n++
      pick(r.i, false)
      rows.value![r.i]!.there = true
    } catch (e) {
      errors.push(`${r.name}: ${apiError(e)}`)
    }
  }
  busy.value = false
  emit('done')
  if (n) toast.add({ title: t('kuma.added', n), color: 'success' })
  if (errors.length) toast.add({ title: t('kuma.failed', errors.length), description: errors.slice(0, 5).join('\n'), color: 'error' })
  else open.value = false
}
</script>

<template>
  <UModal v-model:open="open" :title="t('kuma.title')" :description="t('kuma.intro')" :ui="{ content: 'sm:max-w-xl' }">
    <template #body>
      <div v-if="!rows" class="space-y-4">
        <UFormField :label="t('kuma.file')" :help="t('kuma.fileHelp')">
          <UInput type="file" accept=".json,.txt,application/json,text/plain" class="w-full" @change="file" />
        </UFormField>
        <UFormField :label="t('kuma.paste')" :help="t('kuma.pasteHelp')">
          <UTextarea v-model="pasted" :rows="4" spellcheck="false" class="w-full" :ui="{ base: 'font-mono text-xs' }" placeholder="monitor_status{…} 1" />
        </UFormField>
        <UAlert v-if="failed" color="error" variant="subtle" icon="i-lucide-circle-alert" :title="t('kuma.unreadable')" />
      </div>
      <div v-else class="space-y-4">
        <ul v-if="usable.length" class="max-h-80 divide-y divide-default overflow-auto rounded-lg border border-default">
          <li v-for="r in usable" :key="r.i" class="px-3 py-2.5">
            <UCheckbox :model-value="picked.includes(r.i)" :label="r.name" :description="r.there ? `${r.target} · ${t('kuma.there')}` : r.target" :ui="{ description: 'break-all' }" @update:model-value="(v) => pick(r.i, v === true)" />
          </li>
        </ul>
        <p v-else class="text-sm text-muted">{{ t('kuma.none') }}</p>
        <UFormField v-if="docker" :label="t('kuma.machine')"><USelect v-model="node" :items="nodeItems" class="w-full" /></UFormField>
        <UFormField v-if="notifierItems.length" :label="t('uptime.form.notify')">
          <USelectMenu v-model="chosen" :items="notifierItems" value-key="value" multiple class="w-full" :placeholder="t('uptime.form.notifyNone')" />
        </UFormField>
        <details v-if="skipped.length" class="text-sm">
          <summary class="cursor-pointer text-muted">{{ t('kuma.skipped', skipped.length) }}</summary>
          <ul class="mt-2 space-y-1">
            <li v-for="(r, i) in skipped" :key="i"><span class="font-medium">{{ r.name }}</span> <span class="text-muted">({{ r.kind }}): {{ t(`kuma.skip.${r.skip}`) }}</span></li>
          </ul>
        </details>
      </div>
    </template>
    <template #footer>
      <div class="flex w-full justify-end gap-2">
        <UButton color="neutral" variant="ghost" :label="t(rows ? 'common.back' : 'common.cancel')" :disabled="busy" @click="rows ? (rows = null) : (open = false)" />
        <UButton v-if="!rows" :label="t('kuma.read')" :disabled="!pasted.trim()" @click="read(pasted)" />
        <UButton v-else :label="t('kuma.add', picked.length)" :loading="busy" :disabled="!picked.length" @click="add" />
      </div>
    </template>
  </UModal>
</template>
