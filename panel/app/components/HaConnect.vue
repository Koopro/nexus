<script setup lang="ts">
/** Connects a Home Assistant by address and token, or edits one that is already known. */
import type { HaInstance } from '~/composables/homeassistant'

const props = defineProps<{
  /** Machine whose Nexus talks to Home Assistant. Fixed when editing. */
  node?: string
  /** Editing this instance instead of adding one. */
  instance?: HaInstance
  initialName?: string
  initialUrl?: string
}>()
const emit = defineEmits<{ done: [id: string, node: string]; cancel: [] }>()

const { t } = useI18n()
const toast = useToast()
const { nodes } = useNodes()

const machine = ref(props.node ?? nodes.value[0]?.id ?? 'local')
const name = ref(props.instance?.name ?? props.initialName ?? 'Home Assistant')
const url = ref(props.instance?.url ?? props.initialUrl ?? 'http://')
const token = ref('')
const busy = ref(false)
const error = ref<string | null>(null)

const editing = computed(() => !!props.instance)
// A container on a machine is always reached the same way; its address is not editable.
const fixedUrl = computed(() => !!props.instance?.container)
const machineItems = computed(() => nodes.value.map((n) => ({ label: n.name, value: n.id })))

async function submit() {
  if (busy.value) return
  busy.value = true
  error.value = null
  try {
    const body: Record<string, unknown> = { name: name.value }
    if (!fixedUrl.value) body.url = url.value
    if (token.value.trim() || !editing.value) body.token = token.value.trim()
    let id = props.instance?.id ?? ''
    let res: { id?: string; admin: boolean | null }
    if (editing.value) {
      res = await api(haPath(machine.value, id), { method: 'PUT', body })
    } else {
      res = await api(nodePath(machine.value, 'homeassistant'), { method: 'POST', body })
      id = res.id ?? ''
    }
    toast.add({
      title: editing.value ? t('homeassistant.form.saved') : t('homeassistant.form.connected', { name: name.value }),
      color: 'success',
      icon: 'i-lucide-circle-check',
      duration: 2500,
    })
    if (res.admin === false) toast.add({ title: t('homeassistant.form.notAdmin'), color: 'warning', icon: 'i-lucide-triangle-alert' })
    token.value = ''
    emit('done', id, machine.value)
  } catch (e) {
    error.value = apiError(e)
  } finally {
    busy.value = false
  }
}

async function removeToken() {
  if (!props.instance) return
  busy.value = true
  try {
    await api(haPath(machine.value, props.instance.id), { method: 'PUT', body: { token: '' } })
    toast.add({ title: t('homeassistant.form.saved'), color: 'success', icon: 'i-lucide-circle-check', duration: 2500 })
    emit('done', props.instance.id, machine.value)
  } catch (e) {
    error.value = apiError(e)
  } finally {
    busy.value = false
  }
}
</script>

<template>
  <form class="space-y-4" @submit.prevent="submit">
    <UFormField v-if="!editing && machineItems.length > 1" :label="t('homeassistant.form.machine')" :help="t('homeassistant.form.machineHint')">
      <USelect v-model="machine" :items="machineItems" class="w-full" />
    </UFormField>
    <UFormField :label="t('homeassistant.form.name')">
      <UInput v-model="name" class="w-full" maxlength="64" />
    </UFormField>
    <UFormField v-if="!fixedUrl" :label="t('homeassistant.form.url')" :help="t('homeassistant.form.urlHint')">
      <UInput v-model="url" class="w-full font-mono" inputmode="url" autocomplete="off" spellcheck="false" />
    </UFormField>
    <UFormField :label="t('homeassistant.form.token')" :help="editing && instance?.has_token ? t('homeassistant.form.tokenKeep') : undefined">
      <UInput v-model="token" type="password" class="w-full font-mono" autocomplete="off" spellcheck="false" />
    </UFormField>
    <p class="text-sm text-muted">{{ t('homeassistant.form.tokenHelp') }}</p>
    <p class="flex gap-2 text-xs text-muted">
      <UIcon name="i-lucide-shield-check" class="mt-0.5 size-4 shrink-0" />
      {{ t('homeassistant.form.tokenSafe') }}
    </p>

    <UAlert v-if="error" color="error" variant="subtle" icon="i-lucide-circle-alert" :title="t('homeassistant.form.failed')" :description="error" />

    <div class="flex flex-wrap items-center gap-2">
      <UButton type="submit" :loading="busy" :label="editing ? t('homeassistant.form.save') : t('homeassistant.connectShort')" />
      <UButton color="neutral" variant="ghost" :label="t('homeassistant.form.cancel')" @click="emit('cancel')" />
      <UButton
        v-if="editing && instance?.has_token"
        class="ms-auto"
        color="neutral"
        variant="ghost"
        icon="i-lucide-key-round"
        :label="t('homeassistant.form.removeToken')"
        :disabled="busy"
        @click="removeToken"
      />
    </div>
  </form>
</template>
