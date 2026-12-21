<script setup lang="ts">
import type { WakeTarget } from '~/composables/useWake'

/** Add or edit a device to wake, with an optional weekly schedule. */
const open = defineModel<boolean>('open', { default: false })
const props = defineProps<{ target: Partial<WakeTarget> | null }>()
const emit = defineEmits<{ saved: [target: WakeTarget] }>()
const { t } = useI18n()
const toast = useToast()
const { nodes } = useNodes()
const { save } = useWake()

const form = reactive({ name: '', mac: '', ip: '', via: 'auto', port: 9, scheduled: false, enabled: true, days: [0, 1, 2, 3, 4] as number[], time: '07:00' })
const saving = ref(false)
const isEdit = computed(() => !!props.target?.id)

watch(open, (o) => {
  if (!o) return
  const x = props.target ?? {}
  const s = x.schedule
  Object.assign(form, {
    name: x.name ?? '',
    mac: x.mac ?? '',
    ip: x.ip ?? '',
    via: x.via || 'auto',
    port: x.port || 9,
    scheduled: !!s,
    enabled: s?.enabled ?? true,
    days: s ? [...s.days] : [0, 1, 2, 3, 4],
    time: s ? minuteToTime(s.minute) : '07:00',
  })
})

const viaItems = computed(() => [
  { label: t('wake.form.viaAuto'), value: 'auto' },
  ...nodes.value.map((n) => ({ label: n.name, value: n.id })),
])
const dayNames = computed(() => weekdayNames())
function toggleDay(d: number) {
  form.days = form.days.includes(d) ? form.days.filter((x) => x !== d) : [...form.days, d].sort()
}

const macOk = computed(() => /^([0-9a-f]{2}[:-]?){5}[0-9a-f]{2}$/i.test(form.mac.trim()))
const ipOk = computed(() => !form.ip.trim() || /^(\d{1,3}\.){3}\d{1,3}$/.test(form.ip.trim()))
const canSave = computed(() => form.name.trim() && macOk.value && ipOk.value && (!form.scheduled || form.days.length))

async function submit() {
  if (!canSave.value) return
  saving.value = true
  const [h, m] = form.time.split(':').map(Number)
  try {
    const saved = await save({
      id: props.target?.id,
      name: form.name.trim(),
      mac: form.mac.trim(),
      ip: form.ip.trim() || null,
      via: form.via === 'auto' ? null : form.via,
      node: props.target?.node ?? null,
      port: form.port,
      schedule: form.scheduled ? { enabled: form.enabled, days: form.days, minute: (h ?? 0) * 60 + (m ?? 0), utc_offset: utcOffset() } : null,
    })
    emit('saved', saved)
    open.value = false
  } catch (e) {
    toast.add({ title: t('wake.form.saveFailed'), description: apiError(e), color: 'error' })
  } finally {
    saving.value = false
  }
}
</script>

<template>
  <UModal v-model:open="open" :title="isEdit ? t('wake.form.edit') : t('wake.form.add')">
    <template #body>
      <form id="wake-form" class="space-y-4" @submit.prevent="submit">
        <UFormField :label="t('wake.form.name')" required>
          <UInput v-model="form.name" class="w-full" :placeholder="t('wake.form.namePh')" autofocus />
        </UFormField>
        <div class="grid gap-3 sm:grid-cols-2">
          <UFormField :label="t('wake.form.mac')" required :error="form.mac && !macOk ? t('wake.form.macBad') : undefined">
            <UInput v-model="form.mac" class="w-full font-mono" placeholder="aa:bb:cc:dd:ee:ff" />
          </UFormField>
          <UFormField :label="t('wake.form.ip')" :hint="t('wake.form.optional')" :error="!ipOk ? t('wake.form.ipBad') : undefined">
            <UInput v-model="form.ip" class="w-full font-mono" placeholder="192.168.1.20" />
          </UFormField>
        </div>
        <UFormField :label="t('wake.form.via')" :help="t('wake.form.viaHelp')">
          <USelect v-model="form.via" :items="viaItems" class="w-full" />
        </UFormField>

        <div class="rounded-lg border border-default p-3">
          <USwitch v-model="form.scheduled" :label="t('wake.form.scheduled')" :description="t('wake.form.scheduledHelp')" />
          <div v-if="form.scheduled" class="mt-4 space-y-3">
            <UFormField :label="t('wake.form.days')">
              <div class="flex flex-wrap gap-1">
                <UButton
                  v-for="(d, i) in dayNames"
                  :key="i"
                  size="sm"
                  :color="form.days.includes(i) ? 'primary' : 'neutral'"
                  :variant="form.days.includes(i) ? 'subtle' : 'outline'"
                  :aria-pressed="form.days.includes(i)"
                  :label="d"
                  @click="toggleDay(i)"
                />
              </div>
            </UFormField>
            <div class="flex flex-wrap items-end gap-4">
              <UFormField :label="t('wake.form.time')">
                <UInput v-model="form.time" type="time" class="w-32" />
              </UFormField>
              <USwitch v-if="isEdit" v-model="form.enabled" :label="t('wake.form.active')" class="pb-1.5" />
            </div>
          </div>
        </div>

        <UCollapsible>
          <UButton color="neutral" variant="link" size="xs" trailing-icon="i-lucide-chevron-down" :label="t('wake.form.advanced')" class="px-0" />
          <template #content>
            <UFormField class="mt-2" :label="t('wake.form.port')" :help="t('wake.form.portHelp')">
              <UInputNumber v-model="form.port" :min="1" :max="65535" class="w-32" />
            </UFormField>
          </template>
        </UCollapsible>
      </form>
    </template>
    <template #footer>
      <div class="flex w-full justify-end gap-2">
        <UButton color="neutral" variant="ghost" :label="t('common.cancel')" @click="open = false" />
        <UButton type="submit" form="wake-form" :loading="saving" :disabled="!canSave" :label="t('common.save')" />
      </div>
    </template>
  </UModal>
</template>
