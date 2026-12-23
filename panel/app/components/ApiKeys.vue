<script setup lang="ts">
/** Keys for scripts and other dashboards: viewer or operator, with an end date, shown once. */
import type { Role } from '~/composables/useAccount'

interface ApiKey { id: string; name: string; role: Role; created: number; expires: number; last_used: number | null }
const { t } = useI18n()
const toast = useToast()
const keys = ref<ApiKey[] | null>(null)
async function load() {
  keys.value = await api<ApiKey[]>('/api/keys')
}
onMounted(() => load().catch(() => {}))

const open = ref(false)
const made = ref('')
const busy = ref(false)
const error = ref('')
const form = reactive({ name: '', role: 'viewer' as 'viewer' | 'operator', days: 90 })
const roles = computed(() => (['viewer', 'operator'] as const).map((r) => ({ value: r, label: t(`account.roles.${r}`), description: t(`account.roleText.${r}`) })))
const days = computed(() => [30, 90, 180, 365].map((n) => ({ value: n, label: formatDuration(n * 86_400) })))
function start() {
  Object.assign(form, { name: '', role: 'viewer', days: 90 })
  made.value = error.value = ''
  open.value = true
}
async function create() {
  busy.value = true
  error.value = ''
  try {
    made.value = (await api<{ key: string }>('/api/keys', { method: 'POST', body: { ...form } })).key
    await load()
  } catch (e) {
    error.value = apiError(e)
  } finally {
    busy.value = false
  }
}
// Gone from the page's memory with the dialog.
watch(open, (o) => o || (made.value = ''))
const copied = ref(false)
async function copy() {
  copied.value = await copyText(made.value)
  setTimeout(() => (copied.value = false), 1500)
}
const removing = ref<string | null>(null)
async function remove(k: ApiKey) {
  try {
    await api(`/api/keys/${k.id}`, { method: 'DELETE' })
    await load()
  } catch (e) {
    toast.add({ title: t('common.requestFailed'), description: apiError(e), color: 'error' })
  } finally {
    removing.value = null
  }
}
const ended = (k: ApiKey) => k.expires * 1000 < Date.now()
const date = (s: number) => new Date(s * 1000).toLocaleDateString(intlLocale(), { dateStyle: 'medium' })
</script>

<template>
  <section v-if="keys">
    <div class="flex flex-wrap items-end justify-between gap-3">
      <div class="min-w-0 flex-1 basis-72">
        <h2 class="text-lg font-semibold">{{ t('keys.title') }}</h2>
        <p class="mt-1 text-sm text-muted">{{ t('keys.intro') }}</p>
      </div>
      <UButton color="neutral" variant="outline" icon="i-lucide-key-round" :label="t('keys.add')" @click="start" />
    </div>
    <ul v-if="keys.length" class="mt-4 divide-y divide-default rounded-xl border border-default">
      <li v-for="k in keys" :key="k.id" class="flex flex-wrap items-center gap-3 px-4 py-3">
        <div class="min-w-0 flex-1">
          <p class="flex items-center gap-2 font-medium">
            <span class="truncate">{{ k.name }}</span>
            <UBadge :color="k.role === 'operator' ? 'info' : 'neutral'" variant="subtle" size="sm" :label="t(`account.roles.${k.role}`)" />
          </p>
          <p class="text-xs text-muted">
            <span :class="ended(k) ? 'text-error' : ''">{{ t(ended(k) ? 'keys.ended' : 'keys.ends', { date: date(k.expires) }) }}</span>
            · {{ t('keys.used', { when: formatWhen(k.last_used) }) }}
          </p>
        </div>
        <template v-if="removing === k.id">
          <UButton size="sm" color="error" :label="t('common.delete')" @click="remove(k)" />
          <UButton size="sm" color="neutral" variant="ghost" :label="t('common.keep')" @click="removing = null" />
        </template>
        <UButton v-else size="sm" color="neutral" variant="ghost" icon="i-lucide-trash-2" :aria-label="`${t('common.delete')}: ${k.name}`" @click="removing = k.id" />
      </li>
    </ul>

    <UModal v-model:open="open" :title="t('keys.add')" :dismissible="!made">
      <template #body>
        <div v-if="made" class="space-y-3">
          <p class="text-sm">{{ t('keys.once') }}</p>
          <div class="flex items-center gap-1 rounded-lg bg-elevated px-3 py-2">
            <span class="min-w-0 flex-1 font-mono text-sm break-all select-all">{{ made }}</span>
            <UButton size="xs" color="neutral" variant="ghost" :icon="copied ? 'i-lucide-check' : 'i-lucide-copy'" :aria-label="t('common.copy')" @click="copy" />
          </div>
          <p class="text-sm text-muted">{{ t('keys.how') }}</p>
          <pre class="overflow-x-auto rounded-lg bg-elevated px-3 py-2 font-mono text-xs">Authorization: Bearer nxk_…</pre>
        </div>
        <form v-else id="key-form" class="space-y-4" @submit.prevent="create">
          <UFormField :label="t('common.name')" required>
            <UInput v-model="form.name" autofocus maxlength="60" :placeholder="t('keys.example')" class="w-full" />
          </UFormField>
          <UFormField :label="t('users.role')"><USelect v-model="form.role" :items="roles" class="w-full" /></UFormField>
          <UFormField :label="t('keys.days')"><USelect v-model="form.days" :items="days" class="w-full" /></UFormField>
          <UAlert v-if="error" color="error" variant="subtle" icon="i-lucide-circle-alert" :title="error" />
        </form>
      </template>
      <template #footer>
        <div class="flex w-full justify-end gap-2">
          <UButton v-if="made" :label="t('common.done')" @click="open = false" />
          <template v-else>
            <UButton color="neutral" variant="ghost" :label="t('common.cancel')" @click="open = false" />
            <UButton type="submit" form="key-form" :loading="busy" :disabled="!form.name.trim()" :label="t('keys.create')" />
          </template>
        </div>
      </template>
    </UModal>
  </section>
</template>
