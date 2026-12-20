<script setup lang="ts">
/** Quick notification-only maintenance and existing planned uptime exclusions. */
const props = defineProps<{ monitors: Monitor[] }>()
const { t } = useI18n()
const toast = useToast()
const { can } = useMe()

const { data: windows, refresh } = usePolling(() => api<Maintenance[]>('/api/maintenance'), 30000)
const open = ref(false)
const editing = ref<Maintenance | null>(null)
const removing = ref<string | null>(null)
const quick = ref(false)
const quickBusy = ref(false)
const quickTitle = ref('')
const quickDuration = ref(30)
const quickMonitors = ref<string[]>([])
function openQuick() {
  quickTitle.value = ''
  quickDuration.value = 30
  quickMonitors.value = []
  quick.value = true
}
async function startQuick() {
  if (quickBusy.value || !quickTitle.value.trim() || !quickMonitors.value.length) return
  quickBusy.value = true
  try {
    await api('/api/maintenance/quick', {
      method: 'POST',
      body: { title: quickTitle.value, monitors: quickMonitors.value, minutes: quickDuration.value },
    })
    quick.value = false
    await refresh()
  } catch (e) {
    toast.add({ title: t('uptime.form.saveFailed'), description: apiError(e), color: 'error' })
  } finally {
    quickBusy.value = false
  }
}

const pad = (n: number) => String(n).padStart(2, '0')
function toLocalInput(unix: number) {
  const d = new Date(unix * 1000)
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}:${pad(d.getMinutes())}`
}
const form = reactive({ title: '', monitors: [] as string[], type: 'once' as 'once' | 'weekly', start: '', end: '', days: [6] as number[], time: '03:00', duration: 60, enabled: true })

function edit(w?: Maintenance) {
  editing.value = w ?? null
  const now = Math.floor(Date.now() / 1000)
  Object.assign(form, { title: w?.title ?? '', monitors: [...(w?.monitors ?? [])], enabled: w?.enabled ?? true, type: w?.schedule.type ?? 'once', start: toLocalInput(now), end: toLocalInput(now + 3600), days: [6], time: '03:00', duration: 60 })
  if (w?.schedule.type === 'once') Object.assign(form, { start: toLocalInput(w.schedule.start), end: toLocalInput(w.schedule.end) })
  if (w?.schedule.type === 'weekly') Object.assign(form, { days: [...w.schedule.days], time: `${pad(Math.floor(w.schedule.start_minute / 60))}:${pad(w.schedule.start_minute % 60)}`, duration: w.schedule.duration })
  open.value = true
}

const dayNames = computed(() => {
  // Monday first, in the panel language.
  const base = new Date(Date.UTC(2026, 11, 14))
  return Array.from({ length: 7 }, (_, i) => new Date(base.getTime() + i * 86400000).toLocaleDateString(intlLocale(), { weekday: 'short', timeZone: 'UTC' }))
})
function toggleDay(d: number) {
  form.days = form.days.includes(d) ? form.days.filter((x) => x !== d) : [...form.days, d].sort()
}

async function save() {
  const [h, m] = form.time.split(':').map(Number)
  const schedule: Schedule =
    form.type === 'once'
      ? { type: 'once', start: Math.floor(new Date(form.start).getTime() / 1000), end: Math.floor(new Date(form.end).getTime() / 1000) }
      : { type: 'weekly', days: form.days, start_minute: (h ?? 0) * 60 + (m ?? 0), duration: form.duration, utc_offset: -new Date().getTimezoneOffset() }
  const body = { title: form.title, monitors: form.monitors, enabled: form.enabled, schedule }
  try {
    if (editing.value?.id) await api(`/api/maintenance/${editing.value.id}`, { method: 'PUT', body })
    else await api('/api/maintenance', { method: 'POST', body })
    open.value = false
    await refresh()
  } catch (e) {
    toast.add({ title: t('uptime.form.saveFailed'), description: apiError(e), color: 'error' })
  }
}
async function remove(id: string) {
  try {
    await api(`/api/maintenance/${id}`, { method: 'DELETE' })
    await refresh()
  } catch (e) {
    toast.add({ title: t('uptime.deleteFailed'), description: apiError(e), color: 'error' })
  } finally {
    removing.value = null
  }
}

function describe(w: Maintenance) {
  const s = w.schedule
  const fmt = (u: number) => new Date(u * 1000).toLocaleString(intlLocale(), { dateStyle: 'medium', timeStyle: 'short' })
  if (s.type === 'once') return `${fmt(s.start)} – ${fmt(s.end)}`
  const days = s.days.map((d) => dayNames.value[d]).join(', ')
  return t('uptime.maintenance.weeklyText', { days, time: `${pad(Math.floor(s.start_minute / 60))}:${pad(s.start_minute % 60)}`, duration: formatUptime(s.duration * 60) })
}
const names = (ids: string[]) => (ids.length ? ids.map((id) => props.monitors.find((m) => m.id === id)?.name ?? id).join(', ') : t('uptime.maintenance.allMonitors'))
const monitorItems = computed(() => props.monitors.map((m) => ({ value: m.id, label: m.name })))
</script>

<template>
  <section>
    <div class="flex flex-col items-start gap-3 sm:flex-row sm:justify-between">
      <div>
        <h1 class="text-xl font-semibold tracking-tight">{{ t('uptime.tabs.maintenance') }}</h1>
        <p class="mt-1 max-w-prose text-sm text-muted">{{ t('uptime.maintenance.quickIntro') }}</p>
      </div>
      <UButton v-if="can('operator')" icon="i-lucide-bell-off" :label="t('uptime.maintenance.quickAdd')" :disabled="!monitorItems.length" @click="openQuick" />
    </div>
    <div class="mt-4 flex flex-wrap items-center justify-between gap-2 rounded-xl border border-default px-4 py-3">
      <p class="text-xs text-muted">{{ t('uptime.maintenance.intro') }}</p>
      <UButton v-if="can('operator')" icon="i-lucide-calendar-plus" color="neutral" variant="outline" size="sm" :label="t('uptime.maintenance.add')" @click="edit()" />
    </div>
    <ul v-if="windows?.length" class="mt-4 divide-y divide-default rounded-xl border border-default">
      <li v-for="w in windows" :key="w.id" class="flex items-center gap-3 px-4 py-3">
        <UIcon name="i-lucide-wrench" class="size-4 shrink-0" :class="w.active ? 'text-sky-500' : 'text-dimmed'" />
        <div class="min-w-0 flex-1">
          <p class="break-words font-medium">
            {{ w.title }}
            <UBadge v-if="w.notify_only" color="warning" variant="subtle" size="sm" class="ml-1">{{ t('uptime.maintenance.notificationsOnly') }}</UBadge>
            <UBadge v-if="w.active" color="info" variant="subtle" size="sm" class="ml-1">{{ t('uptime.maintenance.activeNow') }}</UBadge>
            <UBadge v-else-if="!w.enabled" color="neutral" variant="subtle" size="sm" class="ml-1">{{ t('common.off') }}</UBadge>
          </p>
          <p class="break-words text-xs text-muted">{{ describe(w) }} · {{ names(w.monitors) }}</p>
        </div>
        <template v-if="can('operator')">
          <template v-if="removing === w.id">
            <UButton size="sm" color="error" :label="t(w.notify_only ? 'uptime.maintenance.quickEnd' : 'common.delete')" @click="remove(w.id!)" />
            <UButton size="sm" color="neutral" variant="ghost" :label="t('common.keep')" @click="removing = null" />
          </template>
          <UButton v-else-if="w.notify_only" size="sm" color="neutral" variant="outline" :label="t('uptime.maintenance.quickEnd')" @click="removing = w.id!" />
          <template v-else>
            <UButton size="sm" color="neutral" variant="ghost" icon="i-lucide-pencil" :aria-label="t('common.edit')" @click="edit(w)" />
            <UButton size="sm" color="neutral" variant="ghost" icon="i-lucide-trash-2" :aria-label="t('common.delete')" @click="removing = w.id!" />
          </template>
        </template>
      </li>
    </ul>
    <p v-else-if="windows" class="mt-4 rounded-xl border border-dashed border-default px-4 py-8 text-center text-sm text-muted">{{ t('uptime.maintenance.empty') }}</p>

    <UModal v-model:open="quick" :title="t('uptime.maintenance.quickAdd')" :description="t('uptime.maintenance.quickHint')">
      <template #body>
        <form class="space-y-4" @submit.prevent="startQuick">
          <UFormField :label="t('uptime.maintenance.title')" required>
            <UInput v-model="quickTitle" maxlength="120" class="w-full" :placeholder="t('uptime.maintenance.titlePlaceholder')" />
          </UFormField>
          <UFormField :label="t('uptime.maintenance.monitors')" required>
            <USelectMenu v-model="quickMonitors" :items="monitorItems" value-key="value" multiple class="w-full" :placeholder="t('uptime.maintenance.pickMonitors')" />
          </UFormField>
          <UFormField :label="t('uptime.maintenance.duration')" required>
            <div class="flex flex-wrap gap-2">
              <UButton v-for="minutes in [15, 30, 60, 120]" :key="minutes" type="button" size="sm" :color="quickDuration === minutes ? 'primary' : 'neutral'" :variant="quickDuration === minutes ? 'subtle' : 'outline'" :aria-pressed="quickDuration === minutes" :label="`${minutes} min`" @click="quickDuration = minutes" />
            </div>
          </UFormField>
          <div class="flex justify-end gap-2 pt-2">
            <UButton color="neutral" variant="ghost" :label="t('common.cancel')" @click="quick = false" />
            <UButton type="submit" :loading="quickBusy" :disabled="!quickTitle.trim() || !quickMonitors.length || quickMonitors.length > 64" :label="t('uptime.maintenance.quickStart')" />
          </div>
        </form>
      </template>
    </UModal>

    <UModal v-model:open="open" :title="editing ? t('uptime.maintenance.edit') : t('uptime.maintenance.add')">
      <template #body>
        <form class="space-y-4" @submit.prevent="save">
          <UFormField :label="t('uptime.maintenance.title')" required>
            <UInput v-model="form.title" class="w-full" :placeholder="t('uptime.maintenance.titlePlaceholder')" />
          </UFormField>
          <UFormField :label="t('uptime.maintenance.monitors')" :help="t('uptime.maintenance.monitorsHelp')">
            <USelectMenu v-model="form.monitors" :items="monitorItems" value-key="value" multiple class="w-full" :placeholder="t('uptime.maintenance.allMonitors')" />
          </UFormField>
          <UTabs
            v-model="form.type"
            :items="[{ label: t('uptime.maintenance.once'), value: 'once' }, { label: t('uptime.maintenance.weekly'), value: 'weekly' }]"
            :content="false"
            size="sm"
          />
          <div v-if="form.type === 'once'" class="grid grid-cols-2 gap-3">
            <UFormField :label="t('uptime.maintenance.start')"><UInput v-model="form.start" type="datetime-local" class="w-full" /></UFormField>
            <UFormField :label="t('uptime.maintenance.end')"><UInput v-model="form.end" type="datetime-local" class="w-full" /></UFormField>
          </div>
          <template v-else>
            <UFormField :label="t('uptime.maintenance.days')">
              <div class="flex flex-wrap gap-1">
                <UButton
                  v-for="(d, i) in dayNames"
                  :key="i"
                  size="sm"
                  :color="form.days.includes(i) ? 'primary' : 'neutral'"
                  :variant="form.days.includes(i) ? 'solid' : 'outline'"
                  :label="d"
                  @click="toggleDay(i)"
                />
              </div>
            </UFormField>
            <div class="grid grid-cols-2 gap-3">
              <UFormField :label="t('uptime.maintenance.startTime')"><UInput v-model="form.time" type="time" class="w-full" /></UFormField>
              <UFormField :label="t('uptime.maintenance.duration')" :help="t('uptime.maintenance.minutes')">
                <UInputNumber v-model="form.duration" :min="1" :max="10080" :step="15" class="w-full" />
              </UFormField>
            </div>
          </template>
          <USwitch v-model="form.enabled" :label="t('uptime.maintenance.enabled')" />
          <div class="flex justify-end gap-2 pt-2">
            <UButton color="neutral" variant="ghost" :label="t('common.cancel')" @click="open = false" />
            <UButton type="submit" :label="t('common.save')" />
          </div>
        </form>
      </template>
    </UModal>
  </section>
</template>
