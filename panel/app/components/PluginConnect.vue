<script setup lang="ts">
/** Connects an app to an installed plugin, or edits a connection. */
import type { PConnection, PPackage } from '~/composables/plugins'

const props = defineProps<{ node: string; pkg: PPackage; conn?: PConnection; chooseMachine?: boolean }>()
const emit = defineEmits<{ done: [id: string, node: string]; cancel: [] }>()
const { t } = useI18n()
const toast = useToast()
const { nodes } = useNodes()

const machine = ref(props.node)
const name = ref(props.conn?.name ?? props.pkg.name)
const url = ref(props.conn?.url ?? `http://${props.pkg.default_port ? `:${props.pkg.default_port}` : ''}`)
const secret = ref('')
const address = ref(props.conn?.address ?? '')
const allowHttp = ref(props.conn?.allow_http ?? false)
const readonly = ref(props.conn?.readonly ?? false)
const advanced = ref(!!props.conn?.address)
const busy = ref(false)
const error = ref<string | null>(null)

const isHttp = computed(() => url.value.trim().toLowerCase().startsWith('http://'))
const machineItems = computed(() => nodes.value.map((n) => ({ label: n.name, value: n.id })))

async function submit() {
  busy.value = true
  error.value = null
  try {
    const body = {
      package: props.conn ? undefined : props.pkg.id,
      name: name.value,
      url: url.value.trim(),
      secret: secret.value.trim(),
      address: address.value.trim() || null,
      allow_http: isHttp.value && allowHttp.value,
      readonly: readonly.value,
    }
    const res = props.conn
      ? await api<PConnection>(pluginPath(machine.value, `connections/${encodeURIComponent(props.conn.id)}`), { method: 'PUT', body })
      : await api<PConnection>(pluginPath(machine.value, 'connections'), { method: 'POST', body })
    toast.add({ title: t('plugins.connect.saved', { name: name.value }), color: 'success', icon: 'i-lucide-circle-check', duration: 2500 })
    secret.value = ''
    emit('done', res.id, machine.value)
  } catch (e) {
    error.value = apiError(e)
  } finally {
    busy.value = false
  }
}
</script>

<template>
  <form class="space-y-4" @submit.prevent="submit">
    <UFormField v-if="chooseMachine && machineItems.length > 1" :label="t('plugins.connect.machine')" :help="t('plugins.connect.machineHint')">
      <USelect v-model="machine" :items="machineItems" class="w-full" />
    </UFormField>
    <UFormField :label="t('common.name')">
      <UInput v-model="name" class="w-full" maxlength="60" />
    </UFormField>
    <UFormField :label="t('plugins.connect.url')" :help="t('plugins.connect.urlHint')">
      <UInput v-model="url" class="w-full font-mono" inputmode="url" autocomplete="off" spellcheck="false" />
    </UFormField>
    <UFormField :label="ptext(pkg.auth.label)" :help="conn?.has_secret ? t('plugins.connect.keep') : ptext(pkg.auth.help) || undefined">
      <UInput v-model="secret" type="password" class="w-full font-mono" autocomplete="off" spellcheck="false" />
    </UFormField>
    <UCheckbox v-if="isHttp" v-model="allowHttp" :label="t('plugins.connect.allowHttp')" :description="t('plugins.connect.allowHttpHint')" />
    <USwitch v-model="readonly" :label="t('plugins.connect.readonly')" :description="t('plugins.connect.readonlyHint')" />

    <UButton v-if="!advanced" size="xs" color="neutral" variant="link" :label="t('plugins.connect.advanced')" @click="advanced = true" />
    <UFormField v-else :label="t('plugins.connect.address')" :help="t('plugins.connect.addressHint')">
      <UInput v-model="address" class="w-full font-mono" placeholder="192.168.1.10" autocomplete="off" spellcheck="false" />
    </UFormField>

    <p class="flex gap-2 text-xs text-muted">
      <UIcon name="i-lucide-shield-check" class="mt-0.5 size-4 shrink-0" />{{ t('plugins.connect.safe') }}
    </p>
    <UAlert v-if="error" color="error" variant="subtle" icon="i-lucide-circle-alert" :title="t('plugins.connect.failed')" :description="error" />
    <div class="flex gap-2">
      <UButton type="submit" :loading="busy" :label="conn ? t('common.save') : t('plugins.connect.connect')" />
      <UButton color="neutral" variant="ghost" :label="t('common.cancel')" @click="emit('cancel')" />
    </div>
  </form>
</template>
