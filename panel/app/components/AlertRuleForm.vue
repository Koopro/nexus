<script setup lang="ts">
/** Add or edit a device alert rule. */
const props = defineProps<{ rule?: AlertRule | null; notifiers: Notifier[] }>()
const emit = defineEmits<{ saved: [AlertRule]; cancel: [] }>()
const { t } = useI18n()
const toast = useToast()
const { nodes } = useNodes()

const defaults: Record<AlertMetric, { threshold: number; for_secs: number }> = {
  cpu: { threshold: 90, for_secs: 300 },
  memory: { threshold: 90, for_secs: 300 },
  disk: { threshold: 90, for_secs: 0 },
  temperature: { threshold: 80, for_secs: 120 },
  offline: { threshold: 0, for_secs: 120 },
  container: { threshold: 0, for_secs: 60 },
  restarts: { threshold: 0, for_secs: 0 },
  newdevice: { threshold: 0, for_secs: 0 },
  plugin: { threshold: 0, for_secs: 0 },
  health: { threshold: 0, for_secs: 0 },
  service: { threshold: 0, for_secs: 0 },
}

const form = reactive<AlertRule>({
  metric: 'cpu',
  threshold: 90,
  for_secs: 300,
  machines: [],
  filter: '',
  notifiers: props.notifiers.filter((n) => n.default_on).map((n) => n.id!),
  enabled: true,
  repeat_mins: 0,
  ...(props.rule ? JSON.parse(JSON.stringify(props.rule)) : {}),
})
// Minutes are easier to think in than seconds.
const forMinutes = computed({
  get: () => Math.round((form.for_secs / 60) * 10) / 10,
  set: (v: number | null) => (form.for_secs = Math.round((v ?? 0) * 60)),
})

watch(
  () => form.metric,
  (m, old) => {
    if (!old || props.rule?.metric === m) return
    form.threshold = defaults[m].threshold
    form.for_secs = defaults[m].for_secs
    form.filter = ''
  },
)

const metricItems = computed(() => ALERT_METRICS.map((m) => ({ value: m, label: t(`alerts.metric.${m}`), icon: metricIcon(m) })))
const machineItems = computed(() => nodes.value.map((n) => ({ value: n.id, label: n.name })))
const notifierItems = computed(() => props.notifiers.map((n) => ({ value: n.id!, label: n.name })))
const unit = computed(() => (form.metric === 'temperature' ? '°C' : '%'))
const max = computed(() => (form.metric === 'temperature' ? 150 : 100))
const filterLabel = computed(() => t(`alerts.form.filter.${form.metric}`))
const showFilter = computed(() => ['disk', 'temperature', 'container', 'restarts', 'plugin', 'health', 'service'].includes(form.metric))
// A new device is said once: there is nothing to wait out or repeat.
const lasting = computed(() => form.metric !== 'newdevice')
const FILTER_PLACEHOLDER: Partial<Record<AlertMetric, string>> = { disk: '/, /mnt/data', temperature: 'cpu_thermal', container: 'jellyfin, *-db', restarts: 'jellyfin, *-db', plugin: 'Jellyfin*', health: 'sda, md*', service: 'nginx, *-backup' }
const note = computed(() => (['restarts', 'newdevice', 'plugin', 'health', 'service'].includes(form.metric) ? t(`alerts.form.note.${form.metric}`) : undefined))

const saving = ref(false)
async function submit() {
  saving.value = true
  try {
    const body = { ...form }
    delete body.id
    const rule = props.rule?.id
      ? await api<AlertRule>(`/api/alerts/rules/${props.rule.id}`, { method: 'PUT', body })
      : await api<AlertRule>('/api/alerts/rules', { method: 'POST', body })
    emit('saved', rule)
  } catch (e) {
    toast.add({ title: t('alerts.saveFailed'), description: apiError(e), color: 'error' })
  } finally {
    saving.value = false
  }
}
</script>

<template>
  <form class="space-y-4" @submit.prevent="submit">
    <UFormField :label="t('alerts.form.metric')" :help="note">
      <USelect v-model="form.metric" :items="metricItems" class="w-full" />
    </UFormField>

    <div class="grid grid-cols-2 gap-3">
      <UFormField v-if="hasThreshold(form.metric)" :label="`${t('alerts.form.threshold')} (${unit})`" :help="t(`alerts.form.thresholdHelp.${form.metric}`)">
        <UInputNumber v-model="form.threshold" :min="form.metric === 'temperature' ? 20 : 1" :max="max" class="w-full" />
      </UFormField>
      <UFormField v-if="lasting" :label="t('alerts.form.for')" :help="t('alerts.form.forHelp')">
        <UInputNumber v-model="forMinutes" :min="0" :max="1440" :step="0.5" class="w-full" />
      </UFormField>
    </div>

    <UFormField :label="t('alerts.form.machines')" :help="t('alerts.form.machinesHelp')">
      <USelectMenu v-model="form.machines" :items="machineItems" value-key="value" multiple class="w-full" :placeholder="t('alerts.allMachines')" />
    </UFormField>

    <UFormField v-if="showFilter" :label="filterLabel" :hint="t('uptime.form.optional')" :help="t('alerts.form.filterHelp')">
      <UInput v-model="form.filter" class="w-full font-mono" :placeholder="FILTER_PLACEHOLDER[form.metric]" />
    </UFormField>

    <UFormField :label="t('uptime.form.notify')">
      <USelectMenu v-if="notifierItems.length" v-model="form.notifiers" :items="notifierItems" value-key="value" multiple class="w-full" :placeholder="t('uptime.form.notifyNone')" />
      <p v-else class="text-sm text-muted">{{ t('alerts.form.noChannels') }} <NuxtLink to="/monitors?tab=notifications" class="text-primary underline">{{ t('alerts.form.addChannel') }}</NuxtLink></p>
    </UFormField>

    <div class="grid grid-cols-2 gap-3">
      <UFormField v-if="lasting" :label="t('alerts.form.repeat')" :help="t('alerts.form.repeatHelp')">
        <UInputNumber v-model="form.repeat_mins" :min="0" :max="10080" :step="15" class="w-full" />
      </UFormField>
      <UFormField :label="t('alerts.form.enabled')">
        <USwitch v-model="form.enabled" class="mt-1.5" />
      </UFormField>
    </div>

    <div class="flex justify-end gap-2 pt-2">
      <UButton color="neutral" variant="ghost" :label="t('common.cancel')" @click="emit('cancel')" />
      <UButton type="submit" :loading="saving" :label="rule?.id ? t('common.save') : t('alerts.add')" />
    </div>
  </form>
</template>
