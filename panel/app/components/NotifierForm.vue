<script setup lang="ts">
/** Add or edit a notification channel. Stored secrets come back masked and stay as they are unless retyped. */
const props = defineProps<{ notifier?: Notifier | null }>()
const emit = defineEmits<{ saved: []; cancel: [] }>()
const { t } = useI18n()
const toast = useToast()

type Field = { key: string; kind?: 'text' | 'secret' | 'number' | 'select'; placeholder?: string; options?: string[]; help?: boolean; optional?: boolean }
const FIELDS: Record<NotifierType, Field[]> = {
  ntfy: [
    { key: 'server', placeholder: 'https://ntfy.sh' },
    { key: 'topic', placeholder: 'homelab-alerts', help: true },
    { key: 'token', kind: 'secret', optional: true },
    { key: 'priority', kind: 'number' },
  ],
  discord: [{ key: 'webhook_url', kind: 'secret', placeholder: 'https://discord.com/api/webhooks/…', help: true }],
  telegram: [
    { key: 'bot_token', kind: 'secret', placeholder: '123456:ABC…', help: true },
    { key: 'chat_id', placeholder: '123456789', help: true },
  ],
  gotify: [
    { key: 'server', placeholder: 'https://gotify.example.com' },
    { key: 'token', kind: 'secret' },
  ],
  email: [
    { key: 'host', placeholder: 'smtp.gmail.com' },
    { key: 'port', kind: 'number' },
    { key: 'security', kind: 'select', options: ['starttls', 'tls', 'none'] },
    { key: 'username', optional: true },
    { key: 'password', kind: 'secret', optional: true },
    { key: 'from', placeholder: 'Nexus <nexus@example.com>' },
    { key: 'to', placeholder: 'me@example.com', help: true },
  ],
  webhook: [{ key: 'url', kind: 'secret', placeholder: 'https://example.com/hook', help: true }],
  push: [],
}
const DEFAULTS: Record<NotifierType, Record<string, unknown>> = {
  ntfy: { server: 'https://ntfy.sh', topic: '', token: '', priority: 4 },
  discord: { webhook_url: '' },
  telegram: { bot_token: '', chat_id: '' },
  gotify: { server: '', token: '' },
  email: { host: '', port: 587, security: 'starttls', username: '', password: '', from: '', to: '' },
  webhook: { url: '' },
  push: {},
}

const form = reactive<Notifier>(props.notifier ? { ...props.notifier } : { name: '', type: 'ntfy', default_on: true, ...DEFAULTS.ntfy })
const types = computed(() => (Object.keys(FIELDS) as NotifierType[]).map((v) => ({ value: v, label: t(`uptime.channels.${v}`) })))
watch(
  () => form.type,
  (ty, old) => {
    if (!old) return
    for (const k of Object.keys(DEFAULTS[old])) delete form[k]
    Object.assign(form, DEFAULTS[ty])
  },
)

function payload() {
  const p: Record<string, unknown> = { name: form.name, type: form.type, default_on: form.default_on }
  if (form.id) p.id = form.id
  for (const f of FIELDS[form.type]) p[f.key] = form[f.key]
  return p
}

const saving = ref(false)
const testing = ref(false)
async function test() {
  testing.value = true
  try {
    await api('/api/notifiers/test', { method: 'POST', body: payload() })
    toast.add({ title: t('uptime.notifiers.testSent'), color: 'success', icon: 'i-lucide-send' })
  } catch (e) {
    toast.add({ title: t('uptime.notifiers.testFailed'), description: apiError(e), color: 'error' })
  } finally {
    testing.value = false
  }
}
async function save() {
  saving.value = true
  try {
    if (form.id) await api(`/api/notifiers/${form.id}`, { method: 'PUT', body: payload() })
    else await api('/api/notifiers', { method: 'POST', body: payload() })
    emit('saved')
  } catch (e) {
    toast.add({ title: t('uptime.form.saveFailed'), description: apiError(e), color: 'error' })
  } finally {
    saving.value = false
  }
}
</script>

<template>
  <form class="space-y-4" @submit.prevent="save">
    <div class="grid grid-cols-2 gap-3">
      <UFormField :label="t('uptime.notifiers.kind')">
        <USelect v-model="form.type" :items="types" class="w-full" :disabled="!!form.id" />
      </UFormField>
      <UFormField :label="t('common.name')" required>
        <UInput v-model="form.name" class="w-full" :placeholder="t(`uptime.channels.${form.type}`)" />
      </UFormField>
    </div>
    <UFormField
      v-for="f in FIELDS[form.type]"
      :key="`${form.type}-${f.key}`"
      :label="t(`uptime.fields.${f.key}`)"
      :hint="f.optional ? t('uptime.form.optional') : undefined"
      :help="f.help ? t(`uptime.fieldHelp.${form.type}.${f.key}`) : undefined"
    >
      <USelect v-if="f.kind === 'select'" v-model="form[f.key] as string" :items="f.options" class="w-full" />
      <UInputNumber v-else-if="f.kind === 'number'" v-model="form[f.key] as number" :min="1" :max="f.key === 'priority' ? 5 : 65535" class="w-full" />
      <UInput
        v-else
        v-model="form[f.key] as string"
        :type="f.kind === 'secret' ? 'password' : 'text'"
        :placeholder="f.placeholder"
        class="w-full"
        :class="f.kind !== 'secret' && f.key !== 'from' ? 'font-mono' : ''"
        autocomplete="off"
      />
    </UFormField>
    <p v-if="form.type === 'push'" class="text-sm text-muted">{{ t('push.channelHint') }} <NuxtLink to="/account" class="text-primary underline">{{ t('account.title') }}</NuxtLink></p>
    <UCheckbox v-model="form.default_on" :label="t('uptime.notifiers.defaultOn')" />
    <div class="flex gap-2 pt-2">
      <UButton color="neutral" variant="outline" icon="i-lucide-send" :loading="testing" :label="t('uptime.notifiers.test')" @click="test" />
      <span class="flex-1" />
      <UButton color="neutral" variant="ghost" :label="t('common.cancel')" @click="emit('cancel')" />
      <UButton type="submit" :loading="saving" :label="t('common.save')" />
    </div>
  </form>
</template>
