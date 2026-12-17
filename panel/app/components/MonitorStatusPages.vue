<script setup lang="ts">
/** Public status pages: a read-only page per audience, showing only names and states. */
const props = defineProps<{ monitors: Monitor[] }>()
const { t } = useI18n()
const toast = useToast()
const { data: pages, refresh } = usePolling(() => api<StatusPage[]>('/api/status-pages'), 60000)
const open = ref(false)
const editingId = ref<string | null>(null)
const removing = ref<string | null>(null)
const form = reactive<StatusPage>({ id: '', title: '', description: '', monitors: [] })
const origin = import.meta.client ? location.origin : ''

function slugify(s: string) {
  return s.toLowerCase().normalize('NFKD').replace(/[^a-z0-9]+/g, '-').replace(/^-+|-+$/g, '').slice(0, 40)
}
function edit(p?: StatusPage) {
  editingId.value = p?.id ?? null
  Object.assign(form, p ? { ...p, monitors: [...p.monitors] } : { id: '', title: '', description: '', monitors: props.monitors.map((m) => m.id) })
  open.value = true
}
watch(
  () => form.title,
  (title, old) => {
    if (!editingId.value && (!form.id || form.id === slugify(old ?? ''))) form.id = slugify(title)
  },
)
async function save() {
  try {
    if (editingId.value) await api(`/api/status-pages/${editingId.value}`, { method: 'PUT', body: { ...form } })
    else await api('/api/status-pages', { method: 'POST', body: { ...form } })
    open.value = false
    await refresh()
  } catch (e) {
    toast.add({ title: t('uptime.form.saveFailed'), description: apiError(e), color: 'error' })
  }
}
async function remove(id: string) {
  try {
    await api(`/api/status-pages/${id}`, { method: 'DELETE' })
    await refresh()
  } catch (e) {
    toast.add({ title: t('uptime.deleteFailed'), description: apiError(e), color: 'error' })
  } finally {
    removing.value = null
  }
}
const monitorItems = computed(() => props.monitors.map((m) => ({ value: m.id, label: m.name })))
</script>

<template>
  <section>
    <div class="flex items-start gap-4">
      <p class="flex-1 text-sm text-muted">{{ t('uptime.pages.intro') }}</p>
      <UButton icon="i-lucide-plus" color="neutral" variant="outline" :label="t('uptime.pages.add')" @click="edit()" />
    </div>
    <ul v-if="pages?.length" class="mt-4 divide-y divide-default rounded-xl border border-default">
      <li v-for="p in pages" :key="p.id" class="flex items-center gap-3 px-4 py-3">
        <UIcon name="i-lucide-radio-tower" class="size-4 shrink-0 text-muted" />
        <div class="min-w-0 flex-1">
          <p class="font-medium">{{ p.title }}</p>
          <p class="truncate font-mono text-xs text-muted">{{ origin }}/status/{{ p.id }} · {{ t('uptime.pages.count', p.monitors.length) }}</p>
        </div>
        <template v-if="removing === p.id">
          <UButton size="sm" color="error" :label="t('common.delete')" @click="remove(p.id)" />
          <UButton size="sm" color="neutral" variant="ghost" :label="t('common.keep')" @click="removing = null" />
        </template>
        <template v-else>
          <UButton size="sm" color="neutral" variant="ghost" icon="i-lucide-external-link" :to="`/status/${p.id}`" target="_blank" :aria-label="t('uptime.pages.open')" />
          <UButton size="sm" color="neutral" variant="ghost" icon="i-lucide-pencil" :aria-label="t('common.edit')" @click="edit(p)" />
          <UButton size="sm" color="neutral" variant="ghost" icon="i-lucide-trash-2" :aria-label="t('common.delete')" @click="removing = p.id" />
        </template>
      </li>
    </ul>
    <p v-else-if="pages" class="mt-4 rounded-xl border border-dashed border-default px-4 py-8 text-center text-sm text-muted">{{ t('uptime.pages.empty') }}</p>

    <UModal v-model:open="open" :title="editingId ? t('uptime.pages.edit') : t('uptime.pages.add')">
      <template #body>
        <form class="space-y-4" @submit.prevent="save">
          <UFormField :label="t('uptime.pages.title')" required>
            <UInput v-model="form.title" class="w-full" :placeholder="t('uptime.pages.titlePlaceholder')" />
          </UFormField>
          <UFormField :label="t('uptime.pages.address')" :help="`${origin}/status/${form.id || '…'}`">
            <UInput v-model="form.id" class="w-full font-mono" :disabled="!!editingId" />
          </UFormField>
          <UFormField :label="t('uptime.pages.description')" :hint="t('uptime.form.optional')">
            <UTextarea v-model="form.description" class="w-full" :rows="2" />
          </UFormField>
          <UFormField :label="t('uptime.pages.monitors')">
            <USelectMenu v-model="form.monitors" :items="monitorItems" value-key="value" multiple class="w-full" />
          </UFormField>
          <UAlert color="neutral" variant="subtle" icon="i-lucide-eye" :description="t('uptime.pages.privacy')" />
          <div class="flex justify-end gap-2 pt-2">
            <UButton color="neutral" variant="ghost" :label="t('common.cancel')" @click="open = false" />
            <UButton type="submit" :label="t('common.save')" />
          </div>
        </form>
      </template>
    </UModal>
  </section>
</template>
