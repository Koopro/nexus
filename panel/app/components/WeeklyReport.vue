<script setup lang="ts">
/** The weekly report: when it goes out, where to, and what it would say now. */
interface ReportSettings {
  enabled: boolean
  schedule: { mode: string; every_hours: number; time: string; days: number[]; tz: string }
  notifiers: string[]
}
interface ReportState {
  settings: ReportSettings
  next: number | null
  title: string
  text: string
}
const props = defineProps<{ notifiers: Notifier[] }>()
const { t } = useI18n()
const toast = useToast()
const { can } = useMe()

const state = ref<ReportState | null>(null)
const form = ref<ReportSettings | null>(null)
const busy = ref<'save' | 'send' | null>(null)
const preview = ref(false)

function take(s: ReportState) {
  state.value = s
  form.value = JSON.parse(JSON.stringify(s.settings))
  // Shown and saved in this browser's time zone until one was picked.
  if (!form.value!.schedule.tz) form.value!.schedule.tz = Intl.DateTimeFormat().resolvedOptions().timeZone
}
onMounted(async () => {
  try {
    take(await api<ReportState>('/api/report'))
  } catch {
    // An older hub has no report; the section stays away.
  }
})
async function run(kind: 'save' | 'send') {
  busy.value = kind
  try {
    const save = await api<ReportState>('/api/report', { method: 'PUT', body: form.value as unknown as Record<string, unknown> })
    take(save)
    if (kind === 'send') await api('/api/report', { method: 'POST' })
    toast.add({ title: t(kind === 'send' ? 'report.sent' : 'report.saved'), color: 'success', icon: 'i-lucide-circle-check', duration: 2500 })
  } catch (e) {
    toast.add({ title: t('report.failed'), description: apiError(e), color: 'error' })
  } finally {
    busy.value = null
  }
}

const dayItems = computed(() =>
  // 5 January 2026 was a Monday.
  Array.from({ length: 7 }, (_, i) => ({ value: i + 1, label: new Date(Date.UTC(2026, 0, 5 + i)).toLocaleDateString(intlLocale(), { weekday: 'long', timeZone: 'UTC' }) })),
)
const day = computed({
  get: () => form.value?.schedule.days[0] ?? 1,
  set: (d: number) => form.value && (form.value.schedule.days = [d]),
})
const notifierItems = computed(() => props.notifiers.map((n) => ({ value: n.id!, label: n.name })))
</script>

<template>
  <section v-if="state && form">
    <div class="flex items-center justify-between gap-3">
      <h2 class="text-sm font-medium text-muted">{{ t('report.title') }}</h2>
      <UButton size="sm" color="neutral" variant="ghost" :aria-expanded="preview" :label="t(preview ? 'report.hidePreview' : 'report.preview')" @click="preview = !preview" />
    </div>
    <div class="mt-2 space-y-4 rounded-xl border border-default p-4">
      <USwitch v-model="form.enabled" :disabled="!can('operator') || (!notifiers.length && !form.enabled)" :label="t('report.enabled')" :description="t('report.text')" />
      <p v-if="!notifiers.length" class="text-sm text-muted">
        {{ t('alerts.form.noChannels') }}
        <NuxtLink to="/monitors?tab=notifications" class="text-primary underline">{{ t('alerts.form.addChannel') }}</NuxtLink>
      </p>
      <template v-else-if="can('operator')">
        <div class="grid gap-3 sm:grid-cols-3">
          <UFormField :label="t('report.day')"><USelect v-model="day" :items="dayItems" class="w-full" /></UFormField>
          <UFormField :label="t('report.time')" :help="form.schedule.tz"><UInput v-model="form.schedule.time" type="time" class="w-full" /></UFormField>
          <UFormField :label="t('uptime.form.notify')">
            <USelectMenu v-model="form.notifiers" :items="notifierItems" value-key="value" multiple class="w-full" :placeholder="t('uptime.form.notifyNone')" />
          </UFormField>
        </div>
        <div class="flex flex-wrap items-center gap-2">
          <UButton :label="t('common.save')" :loading="busy === 'save'" :disabled="!!busy || (form.enabled && !form.notifiers.length)" @click="run('save')" />
          <UButton color="neutral" variant="outline" icon="i-lucide-send" :label="t('report.send')" :loading="busy === 'send'" :disabled="!!busy || !form.notifiers.length" @click="run('send')" />
          <span v-if="state.next" class="text-sm text-muted">{{ t('report.next', { when: dateTime(state.next) }) }}</span>
        </div>
      </template>
      <div v-if="preview" class="rounded-lg bg-elevated/50 p-3 text-sm">
        <p class="font-medium">{{ state.title }}</p>
        <p class="mt-1 break-words whitespace-pre-line text-muted">{{ state.text }}</p>
      </div>
    </div>
  </section>
</template>
