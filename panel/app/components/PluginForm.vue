<script setup lang="ts">
/** A plugin's settings form: loads the app's current values, shows what changes, saves only those. */
import type { PText } from '~/composables/plugins'

interface Field {
  field: string
  label: PText
  type: 'bool' | 'number' | 'text' | 'select'
  help: PText
  options: { value: unknown; label: PText }[]
  min: number | null
  max: number | null
  value: unknown
}

const props = defineProps<{ node: string; conn: string; form: string }>()
const emit = defineEmits<{ close: [] }>()
const { t } = useI18n()
const toast = useToast()

const path = computed(() => pluginPath(props.node, `connections/${encodeURIComponent(props.conn)}/forms/${encodeURIComponent(props.form)}`))
const data = ref<{ title: PText; help: PText; fields: Field[] } | null>(null)
const values = ref<Record<string, unknown>>({})
const error = ref<string | null>(null)
const busy = ref(false)
const step = ref<'edit' | 'review'>('edit')

onMounted(async () => {
  try {
    data.value = await api(path.value)
    values.value = Object.fromEntries(data.value!.fields.map((f) => [f.field, f.value]))
  } catch (e) {
    error.value = apiError(e)
  }
})

const show = (f: Field, v: unknown) => {
  if (f.type === 'select') return ptext(f.options.find((o) => o.value === v)?.label) || String(v ?? '–')
  return pformat(v as string | number | boolean | null, f.type === 'bool' ? 'bool' : 'text')
}
const changes = computed(() => (data.value?.fields ?? []).filter((f) => values.value[f.field] !== f.value))

async function save() {
  busy.value = true
  error.value = null
  try {
    await api(path.value, { method: 'POST', body: { values: Object.fromEntries(changes.value.map((f) => [f.field, values.value[f.field]])) } })
    toast.add({ title: t('plugins.form.saved'), color: 'success', icon: 'i-lucide-circle-check', duration: 2500 })
    emit('close')
  } catch (e) {
    error.value = apiError(e)
    step.value = 'edit'
  } finally {
    busy.value = false
  }
}
</script>

<template>
  <UModal :open="true" :title="data ? ptext(data.title) : t('common.loading')" :description="data?.help ? ptext(data.help) : undefined" @update:open="(o: boolean) => { if (!o) emit('close') }">
    <template #body>
      <UAlert v-if="error" class="mb-4" color="error" variant="subtle" icon="i-lucide-circle-alert" :description="error" />
      <USkeleton v-if="!data && !error" class="h-40" />

      <form v-else-if="data && step === 'edit'" class="space-y-4" @submit.prevent="step = 'review'">
        <UFormField v-for="f in data.fields" :key="f.field" :label="ptext(f.label)" :help="ptext(f.help) || undefined">
          <USwitch v-if="f.type === 'bool'" :model-value="!!values[f.field]" @update:model-value="(v: boolean) => (values[f.field] = v)" />
          <UInputNumber v-else-if="f.type === 'number'" :model-value="Number(values[f.field])" :min="f.min ?? undefined" :max="f.max ?? undefined" class="w-full" @update:model-value="(v: number | null) => (values[f.field] = v)" />
          <USelect
            v-else-if="f.type === 'select'"
            :model-value="String(values[f.field])"
            :items="f.options.map((o) => ({ label: ptext(o.label), value: String(o.value) }))"
            class="w-full"
            @update:model-value="(v: string) => (values[f.field] = f.options.find((o) => String(o.value) === v)?.value)"
          />
          <UInput v-else :model-value="String(values[f.field] ?? '')" class="w-full" maxlength="2000" @update:model-value="(v: string | number) => (values[f.field] = String(v))" />
        </UFormField>
        <div class="flex gap-2">
          <UButton type="submit" :disabled="!changes.length" :label="t('plugins.form.review', changes.length)" />
          <UButton color="neutral" variant="ghost" :label="t('common.cancel')" @click="emit('close')" />
        </div>
      </form>

      <div v-else-if="data" class="space-y-4">
        <p class="text-sm text-muted">{{ t('plugins.form.reviewText') }}</p>
        <ul class="divide-y divide-default rounded-xl border border-default text-sm">
          <li v-for="f in changes" :key="f.field" class="flex flex-wrap items-baseline gap-x-2 px-3 py-2">
            <span class="font-medium">{{ ptext(f.label) }}</span>
            <span class="text-muted line-through">{{ show(f, f.value) }}</span>
            <UIcon name="i-lucide-arrow-right" class="size-3.5 self-center text-dimmed" />
            <span>{{ show(f, values[f.field]) }}</span>
          </li>
        </ul>
        <div class="flex gap-2">
          <UButton color="warning" :loading="busy" :label="t('plugins.form.save')" @click="save" />
          <UButton color="neutral" variant="ghost" :label="t('common.back')" @click="step = 'edit'" />
        </div>
      </div>
    </template>
  </UModal>
</template>
