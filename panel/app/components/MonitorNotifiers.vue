<script setup lang="ts">
/** Notification channels: where down/up alerts go. */
const { t } = useI18n()
const toast = useToast()
const { data: notifiers, refresh } = usePolling(() => api<Notifier[]>('/api/notifiers'), 30000)
const emit = defineEmits<{ changed: [] }>()
const open = ref(false)
const editing = ref<Notifier | null>(null)
const removing = ref<string | null>(null)

function edit(n?: Notifier) {
  editing.value = n ?? null
  open.value = true
}
async function saved() {
  open.value = false
  await refresh()
  emit('changed')
}
async function remove(id: string) {
  try {
    await api(`/api/notifiers/${id}`, { method: 'DELETE' })
    await refresh()
    emit('changed')
  } catch (e) {
    toast.add({ title: t('uptime.deleteFailed'), description: apiError(e), color: 'error' })
  } finally {
    removing.value = null
  }
}

// Messages leave without anyone looking at the panel, so they have one language for everyone.
const { can } = useMe()
const { locales } = useI18n()
const language = ref<string>()
onMounted(async () => {
  language.value = (await api<{ language: string }>('/api/notifiers/language').catch(() => null))?.language
})
async function setLanguage(l: string) {
  try {
    await api('/api/notifiers/language', { method: 'PUT', body: { language: l } })
    language.value = l
  } catch (e) {
    toast.add({ title: t('common.requestFailed'), description: apiError(e), color: 'error' })
  }
}
const icon: Record<string, string> = {
  ntfy: 'i-lucide-bell-ring',
  discord: 'i-lucide-message-circle',
  telegram: 'i-lucide-send',
  gotify: 'i-lucide-bell',
  email: 'i-lucide-mail',
  webhook: 'i-lucide-webhook',
  push: 'i-lucide-smartphone',
}
</script>

<template>
  <section>
    <div class="flex flex-wrap items-center justify-between gap-3">
      <p class="max-w-prose text-sm text-muted">{{ t('uptime.notifiers.intro') }}</p>
      <UButton icon="i-lucide-plus" :label="t('uptime.notifiers.add')" @click="edit()" />
    </div>
    <ul v-if="notifiers?.length" class="mt-4 divide-y divide-default rounded-xl border border-default">
      <li v-for="n in notifiers" :key="n.id" class="flex items-center gap-3 px-4 py-3">
        <UIcon :name="icon[n.type] ?? 'i-lucide-bell'" class="size-4 shrink-0 text-muted" />
        <div class="min-w-0 flex-1">
          <p class="font-medium">
            {{ n.name }}
            <span class="text-xs font-normal text-muted">· {{ t(`uptime.channels.${n.type}`) }}</span>
          </p>
          <p v-if="n.last_error" class="truncate text-xs text-error">{{ t('uptime.notifiers.lastError', { when: relativeTime(n.last_error.time * 1000) }) }}: {{ n.last_error.message }}</p>
          <p v-else-if="n.default_on" class="text-xs text-muted">{{ t('uptime.notifiers.defaultOnShort') }}</p>
        </div>
        <template v-if="removing === n.id">
          <UButton size="sm" color="error" :label="t('common.delete')" @click="remove(n.id!)" />
          <UButton size="sm" color="neutral" variant="ghost" :label="t('common.keep')" @click="removing = null" />
        </template>
        <template v-else>
          <UButton size="sm" color="neutral" variant="ghost" icon="i-lucide-pencil" :aria-label="t('common.edit')" @click="edit(n)" />
          <UButton size="sm" color="neutral" variant="ghost" icon="i-lucide-trash-2" :aria-label="t('common.delete')" @click="removing = n.id!" />
        </template>
      </li>
    </ul>
    <p v-else-if="notifiers" class="mt-4 rounded-xl border border-dashed border-default px-4 py-8 text-center text-sm text-muted">{{ t('uptime.notifiers.empty') }}</p>
    <div v-if="language && can('admin')" class="mt-5 flex flex-wrap items-center gap-3 text-sm">
      <label for="message-language" class="text-muted">{{ t('push.language') }}</label>
      <USelect id="message-language" :model-value="language" :items="locales.map((l) => ({ value: l.code as string, label: l.name }))" class="w-36" @update:model-value="setLanguage" />
    </div>

    <UModal v-model:open="open" :title="editing ? t('uptime.notifiers.edit') : t('uptime.notifiers.add')">
      <template #body>
        <NotifierForm :notifier="editing" @saved="saved" @cancel="open = false" />
      </template>
    </UModal>
  </section>
</template>
