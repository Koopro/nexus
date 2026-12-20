<script setup lang="ts">
import type { AlertSavedView, AlertViewFilter, AlertViewStatus } from '~/utils/alertSavedViews'
import { alertViewKey, DEFAULT_ALERT_VIEW, MAX_ALERT_VIEWS, readAlertViews, safeAlertView } from '~/utils/alertSavedViews'

const props = defineProps<{ machines: { id: string; name: string }[] }>()
const filter = defineModel<AlertViewFilter>({ required: true })
const { t } = useI18n()
const { me } = useMe()
const views = ref<AlertSavedView[]>([])
const storageFailed = ref(false)
const mounted = ref(false)
const editing = ref(false)
const label = ref('')
const error = ref('')
const chosen = ref('')
const ALL_MACHINES = '@all'
const key = computed(() => me.value ? alertViewKey(me.value.id) : null)
const machineItems = computed(() => [
  { label: t('alerts.allMachines'), value: ALL_MACHINES },
  ...props.machines.map((machine) => ({ label: machine.name, value: machine.id })),
  ...(filter.value.machine && !props.machines.some((m) => m.id === filter.value.machine)
    ? [{ label: t('alertViews.missingMachine'), value: filter.value.machine }]
    : []),
])
const statuses = computed(() => (['all', 'open', 'recovered'] as const).map((value) => ({ value, label: t(`alertViews.status.${value}`) })))
const nonDefault = computed(() => !!filter.value.machine || filter.value.status !== 'all')

function refresh() {
  if (!mounted.value || !key.value) { views.value = []; return }
  try {
    views.value = readAlertViews(localStorage.getItem(key.value))
    storageFailed.value = false
  } catch {
    views.value = []
    storageFailed.value = true
  }
}
function storageChanged(event: StorageEvent) {
  if (event.key === key.value || event.key === null) refresh()
}
onMounted(() => {
  mounted.value = true
  refresh()
  window.addEventListener('storage', storageChanged)
})
onBeforeUnmount(() => window.removeEventListener('storage', storageChanged))
watch(key, () => { reset(); editing.value = false; error.value = ''; refresh() })

function reset() {
  filter.value = { ...DEFAULT_ALERT_VIEW }
  chosen.value = ''
}
function setMachine(machine: string) {
  filter.value = { ...filter.value, machine: machine === ALL_MACHINES ? '' : machine }
  chosen.value = ''
}
function setStatus(status: AlertViewStatus) {
  filter.value = { ...filter.value, status }
  chosen.value = ''
}
function apply(name: string) {
  const view = views.value.find((row) => row.label === name)
  if (!view) return
  filter.value = { machine: view.machine, status: view.status }
  chosen.value = view.label
}
function start() {
  label.value = ''
  error.value = ''
  editing.value = true
}
function store(next: AlertSavedView[]): boolean {
  if (!key.value) return false
  try {
    if (next.length) localStorage.setItem(key.value, JSON.stringify(next))
    else localStorage.removeItem(key.value)
    views.value = next
    storageFailed.value = false
    return true
  } catch {
    storageFailed.value = true
    return false
  }
}
function save() {
  refresh()
  if (storageFailed.value) return
  const safe = safeAlertView({ ...filter.value, label: label.value })
  if (!safe) { error.value = t('alertViews.invalid'); return }
  if (views.value.some((row) => row.label === safe.label)) { error.value = t('alertViews.duplicate'); return }
  if (views.value.length >= MAX_ALERT_VIEWS) { error.value = t('alertViews.limit', { n: MAX_ALERT_VIEWS }); return }
  if (store([...views.value, safe])) {
    chosen.value = safe.label
    editing.value = false
  }
}
function remove(name: string) {
  refresh()
  if (storageFailed.value) return
  if (store(views.value.filter((row) => row.label !== name)) && chosen.value === name) chosen.value = ''
}
</script>

<template>
  <div class="space-y-3 rounded-xl border border-default p-3 sm:p-4">
    <div class="flex flex-wrap items-end gap-2">
      <UFormField :label="t('alertViews.machine')" class="min-w-36 flex-1">
        <USelect :model-value="filter.machine || ALL_MACHINES" :items="machineItems" class="w-full" @update:model-value="setMachine" />
      </UFormField>
      <UFormField :label="t('alertViews.statusLabel')" class="min-w-36 flex-1">
        <USelect :model-value="filter.status" :items="statuses" class="w-full" @update:model-value="setStatus" />
      </UFormField>
      <div class="flex flex-wrap gap-2">
        <UButton v-if="nonDefault" icon="i-lucide-filter-x" color="neutral" variant="ghost" :label="t('alertViews.reset')" @click="reset" />
        <UButton v-if="key" icon="i-lucide-bookmark-plus" color="neutral" variant="outline" :label="t('alertViews.save')" :disabled="!nonDefault" @click="start" />
      </div>
    </div>

    <div v-if="views.length" class="flex flex-wrap items-center gap-2">
      <span class="text-xs font-medium text-muted">{{ t('alertViews.saved') }}</span>
      <div v-for="view in views" :key="view.label" class="inline-flex max-w-full items-center rounded-lg border border-default">
        <UButton
          class="min-w-0" :ui="{ label: 'truncate' }" color="neutral"
          :variant="chosen === view.label ? 'soft' : 'ghost'" size="sm" :label="view.label"
          :aria-pressed="chosen === view.label" @click="apply(view.label)"
        />
        <UButton
          icon="i-lucide-x" color="neutral" variant="ghost" size="sm"
          :aria-label="t('alertViews.removeNamed', { name: view.label })" @click="remove(view.label)"
        />
      </div>
    </div>
    <p v-if="storageFailed" role="status" class="text-sm text-warning">{{ t('alertViews.unavailable') }}</p>

    <UModal v-model:open="editing" :title="t('alertViews.save')" :description="t('alertViews.localOnly')">
      <template #body>
        <form class="space-y-4" @submit.prevent="save">
          <UFormField :label="t('alertViews.name')" :error="error || (storageFailed ? t('alertViews.unavailable') : undefined)" required>
            <UInput v-model="label" maxlength="96" class="w-full" autocomplete="off" @update:model-value="error = ''" />
          </UFormField>
          <div class="flex justify-end gap-2">
            <UButton color="neutral" variant="ghost" :label="t('common.cancel')" @click="editing = false" />
            <UButton type="submit" :label="t('common.save')" :disabled="!label.trim()" />
          </div>
        </form>
      </template>
    </UModal>
  </div>
</template>
