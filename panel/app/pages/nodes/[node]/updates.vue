<script setup lang="ts">
import type { AutoUpdateSettings, AutoUpdateState, UpdateAlertSettings, UpdateEntry, UpdatePolicy, UpdateTarget } from '~/composables/autoupdate'
import type { Notifier } from '~/composables/useMonitors'

const route = useRoute()
const node = computed(() => String(route.params.node))
const { t } = useI18n()
const toast = useToast()
const runner = useJobRunner(node)

const state = usePolling(() => api<AutoUpdateState>(nodePath(node.value, 'autoupdate')), 15000)
const history = usePolling(() => api<{ entries: UpdateEntry[] }>(nodePath(node.value, 'autoupdate/history')), 30000)
function refreshAll() {
  state.refresh()
  history.refresh()
}
const { can } = useMe()
const canManage = computed(() => state.data.value?.can_manage !== false && can('operator'))
const saved = computed(() => state.data.value?.settings)

// ---------------------------------------------------------------------------------------------
// Schedule. Days and time are shown and saved in the browser's time zone.

const days = weekdayNames()
const browserOffset = -new Date().getTimezoneOffset()
const form = reactive({ enabled: false, days: [] as number[], time: '04:00', default_policy: 'notify' as UpdatePolicy, cleanup: true, verify_secs: 30 })
const loadedFrom = ref('')

/** Moves a schedule saved in another UTC offset (e.g. before a DST change) into this one. */
function toBrowserZone(s: AutoUpdateSettings): { days: number[]; minute: number } {
  const shift = browserOffset - s.utc_offset
  if (!shift) return { days: [...s.days], minute: s.minute }
  const week = 7 * 1440
  const moved = s.days.map((d) => (((d * 1440 + s.minute + shift) % week) + week) % week)
  return { days: [...new Set(moved.map((m) => Math.floor(m / 1440)))].sort(), minute: (moved[0] ?? s.minute) % 1440 }
}

watch(saved, (s) => {
  if (!s) return
  const key = JSON.stringify(s)
  // Don't overwrite what someone is typing when the poll brings the same settings back.
  if (key === loadedFrom.value) return
  loadedFrom.value = key
  const z = toBrowserZone(s)
  Object.assign(form, { enabled: s.enabled, days: z.days, time: minuteToTime(z.minute), default_policy: s.default_policy, cleanup: s.cleanup, verify_secs: s.verify_secs })
}, { immediate: true })

const dirty = computed(() => {
  const s = saved.value
  if (!s) return false
  const z = toBrowserZone(s)
  return form.enabled !== s.enabled || form.days.join() !== z.days.join() || timeToMinute(form.time) !== z.minute || form.default_policy !== s.default_policy || form.cleanup !== s.cleanup || form.verify_secs !== s.verify_secs
})

function toggleDay(d: number) {
  form.days = form.days.includes(d) ? form.days.filter((x) => x !== d) : [...form.days, d].sort()
}

const saving = ref(false)
async function put(settings: AutoUpdateSettings) {
  await api(nodePath(node.value, 'autoupdate'), { method: 'PUT', body: settings as unknown as Record<string, unknown> })
  await state.refresh()
}
async function saveSchedule() {
  if (!saved.value) return
  saving.value = true
  try {
    await put({ ...saved.value, enabled: form.enabled, days: form.days, minute: timeToMinute(form.time), utc_offset: browserOffset, default_policy: form.default_policy, cleanup: form.cleanup, verify_secs: Number(form.verify_secs) })
    toast.add({ title: t('updates.saved'), color: 'success', icon: 'i-lucide-circle-check', duration: 2000 })
  } catch (e) {
    toast.add({ title: t('updates.saveFailed'), description: apiError(e), color: 'error' })
  } finally {
    saving.value = false
  }
}

const policyItems = computed(() => [
  { value: 'auto', label: t('updates.policy.auto') },
  { value: 'notify', label: t('updates.policy.notify') },
  { value: 'off', label: t('updates.policy.off') },
])

const lastSummary = computed(() => {
  const r = state.data.value?.last_result
  if (!r) return ''
  if (r.error) return r.error
  return t('updates.schedule.result', { updated: r.updated ?? 0, failed: r.failed ?? 0, waiting: r.available ?? 0 })
})
function entryText(e: UpdateEntry): string {
  switch (e.kind) {
    case 'updated':
      return e.to ? (e.from ? t('updates.history.fromTo', { from: e.from, to: e.to }) : t('updates.history.to', { to: e.to })) : ''
    case 'rolled_back':
      return e.reason ? `${e.reason}. ${t('updates.history.rolledBackNote')}` : e.message
    case 'failed':
      return e.reason ?? e.message
    case 'held':
      return t('updates.history.heldNote')
    default:
      return ''
  }
}

const fmtTime = (unix: number) => new Date(unix * 1000).toLocaleString(intlLocale(), { weekday: 'short', day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' })

// ---------------------------------------------------------------------------------------------
// Containers, grouped by stack

const groups = computed(() => {
  const m = new Map<string, UpdateTarget[]>()
  for (const c of state.data.value?.containers ?? []) {
    const k = c.stack ?? ''
    m.set(k, [...(m.get(k) ?? []), c])
  }
  // Stacks first (by name), containers without a stack last.
  return [...m.entries()].sort(([a], [b]) => (a === '' ? 1 : b === '' ? -1 : a.localeCompare(b)))
})
const counts = computed(() => {
  const c = { auto: 0, notify: 0, off: 0 }
  for (const x of state.data.value?.containers ?? []) c[x.policy]++
  return c
})

/** The select value for a container or stack: its own rule, or "inherit". */
function ruleOf(key: string): string {
  return saved.value?.rules[key] ?? 'inherit'
}
function inheritLabel(stack: string | null): string {
  if (stack && saved.value?.rules[`stack:${stack}`]) return t('updates.policy.likeStack', { policy: t(`updates.policy.${saved.value.rules[`stack:${stack}`]}`) })
  return t('updates.policy.likeDefault', { policy: t(`updates.policy.${saved.value?.default_policy ?? 'notify'}`) })
}
function itemsFor(inherit: string) {
  return [{ value: 'inherit', label: inherit }, ...policyItems.value]
}
const savingRule = ref<string | null>(null)
async function setRule(key: string, value: string) {
  if (!saved.value) return
  const rules = { ...saved.value.rules }
  if (value === 'inherit') delete rules[key]
  else rules[key] = value as UpdatePolicy
  savingRule.value = key
  try {
    await put({ ...saved.value, rules })
  } catch (e) {
    toast.add({ title: t('updates.saveFailed'), description: apiError(e), color: 'error' })
  } finally {
    savingRule.value = null
  }
}

const held = computed(() => new Set(state.data.value?.held ?? []))
async function release(image: string) {
  try {
    await api(nodePath(node.value, 'autoupdate/release'), { method: 'POST', body: { image } })
    toast.add({ title: t('updates.released', { image }), color: 'success', icon: 'i-lucide-circle-check', duration: 2500 })
    await state.refresh()
  } catch (e) {
    toast.add({ title: t('updates.saveFailed'), description: apiError(e), color: 'error' })
  }
}

function runNow() {
  const running = state.data.value?.job
  if (running) runner.watchJob(running, () => refreshAll())
  else runner.start('autoupdate/run', {}, () => refreshAll())
}

// ---------------------------------------------------------------------------------------------
// Notifications (hub-wide, for every machine)

const notifiers = ref<Notifier[]>([])
const alerts = ref<UpdateAlertSettings | null>(null)
onMounted(async () => {
  const [n, a] = await Promise.all([api<Notifier[]>('/api/notifiers').catch(() => []), api<UpdateAlertSettings>('/api/update-alerts').catch(() => null)])
  notifiers.value = n
  alerts.value = a
})
async function saveAlerts() {
  if (!alerts.value) return
  try {
    await api('/api/update-alerts', { method: 'PUT', body: alerts.value as unknown as Record<string, unknown> })
  } catch (e) {
    toast.add({ title: t('updates.saveFailed'), description: apiError(e), color: 'error' })
  }
}
function toggleNotifier(id: string, on: boolean) {
  if (!alerts.value) return
  alerts.value.notifiers = on ? [...alerts.value.notifiers, id] : alerts.value.notifiers.filter((x) => x !== id)
  saveAlerts()
}
</script>

<template>
  <UDashboardPanel :id="`updates-${node}`">
    <template #header>
      <NodeShell :node="node">
        <template #right>
          <UButton v-if="canManage" icon="i-lucide-play" :loading="!!state.data.value?.job" :label="state.data.value?.job ? t('updates.running') : t('updates.runNow')" @click="runNow" />
        </template>
      </NodeShell>
    </template>

    <template #body>
      <div class="mx-auto w-full max-w-5xl space-y-8">
        <UAlert v-if="state.data.value?.can_manage === false" color="neutral" variant="subtle" icon="i-lucide-lock" :title="t('docker.manageOff')" />
        <UAlert v-if="state.error.value" color="error" variant="subtle" icon="i-lucide-circle-alert" :title="state.error.value" />
        <div v-else-if="state.loading.value" class="space-y-3">
          <USkeleton class="h-40 rounded-xl" />
          <USkeleton v-for="i in 4" :key="i" class="h-12 rounded-lg" />
        </div>

        <template v-else-if="state.data.value">
          <!-- Schedule -->
          <section class="rounded-xl border border-default">
            <div class="flex items-start gap-4 border-b border-default px-5 py-4">
              <div class="min-w-0 flex-1">
                <h2 class="font-semibold">{{ t('updates.schedule.title') }}</h2>
                <p class="mt-0.5 text-sm text-muted">{{ t('updates.schedule.intro') }}</p>
              </div>
              <USwitch v-model="form.enabled" :disabled="!canManage" :aria-label="t('updates.schedule.enabled')" />
            </div>
            <div class="space-y-5 px-5 py-4" :class="{ 'opacity-60': !form.enabled }">
              <div class="flex flex-wrap items-end gap-x-8 gap-y-4">
                <UFormField :label="t('updates.schedule.days')">
                  <div class="flex flex-wrap gap-1">
                    <UButton
                      v-for="(d, i) in days"
                      :key="i"
                      size="sm"
                      :color="form.days.includes(i) ? 'primary' : 'neutral'"
                      :variant="form.days.includes(i) ? 'subtle' : 'outline'"
                      :aria-pressed="form.days.includes(i)"
                      :label="d"
                      class="min-w-11 justify-center"
                      :disabled="!canManage"
                      @click="toggleDay(i)"
                    />
                  </div>
                </UFormField>
                <UFormField :label="t('updates.schedule.time')">
                  <UInput v-model="form.time" type="time" class="w-32" :disabled="!canManage" />
                </UFormField>
                <UFormField :label="t('updates.schedule.default')" :description="t('updates.schedule.defaultHint')">
                  <USelect v-model="form.default_policy" :items="policyItems" class="w-52" :disabled="!canManage" />
                </UFormField>
              </div>
              <div class="flex flex-wrap items-center gap-x-8 gap-y-3">
                <UCheckbox v-model="form.cleanup" :label="t('updates.schedule.cleanup')" :disabled="!canManage" />
                <div class="flex items-center gap-2 text-sm">
                  <span>{{ t('updates.schedule.verifyBefore') }}</span>
                  <UInput v-model.number="form.verify_secs" type="number" min="5" max="600" class="w-20 shrink-0" :aria-label="t('updates.schedule.verifyBefore')" :disabled="!canManage" />
                  <span>{{ t('updates.schedule.verifyAfter') }}</span>
                </div>
              </div>
            </div>
            <div class="flex flex-wrap items-center gap-3 border-t border-default px-5 py-3 text-sm">
              <span v-if="saved?.enabled && state.data.value.next_run" class="text-muted">
                {{ t('updates.schedule.next', { time: fmtTime(state.data.value.next_run) }) }}
              </span>
              <span v-else class="text-muted">{{ t('updates.schedule.off') }}</span>
              <span v-if="state.data.value.last_run" class="text-dimmed">· {{ t('updates.schedule.last', { time: relativeTime(state.data.value.last_run * 1000), summary: lastSummary }) }}</span>
              <UButton v-if="canManage" class="ml-auto" :disabled="!dirty || (form.enabled && !form.days.length)" :loading="saving" :label="t('common.save')" @click="saveSchedule" />
            </div>
          </section>

          <!-- Containers -->
          <section>
            <div class="mb-3 flex items-end gap-4">
              <div class="flex-1">
                <h2 class="font-semibold">{{ t('updates.containers.title') }}</h2>
                <p class="mt-0.5 text-sm text-muted">{{ t('updates.containers.summary', { auto: counts.auto, notify: counts.notify, off: counts.off }) }}</p>
              </div>
            </div>
            <div v-if="!state.data.value.containers.length" class="rounded-xl border border-dashed border-default py-12 text-center text-sm text-muted">
              {{ t('updates.containers.empty') }}
            </div>
            <div v-else class="overflow-hidden rounded-xl border border-default">
              <template v-for="[stack, list] in groups" :key="stack">
                <div class="flex items-center gap-3 border-b border-default bg-elevated/50 px-4 py-2">
                  <UIcon :name="stack ? 'i-lucide-layers' : 'i-lucide-box'" class="size-4 text-muted" />
                  <span class="flex-1 truncate text-sm font-medium">{{ stack || t('updates.containers.standalone') }}</span>
                  <USelect
                    v-if="stack"
                    :model-value="ruleOf(`stack:${stack}`)"
                    :items="itemsFor(t('updates.policy.likeDefault', { policy: t(`updates.policy.${saved?.default_policy ?? 'notify'}`) }))"
                    size="sm"
                    class="w-56"
                    :loading="savingRule === `stack:${stack}`"
                    :disabled="!canManage"
                    :aria-label="t('updates.containers.stackPolicy', { stack })"
                    @update:model-value="(v) => setRule(`stack:${stack}`, String(v))"
                  />
                </div>
                <ul class="divide-y divide-default border-b border-default last:border-b-0">
                  <li v-for="c in list" :key="c.id" class="flex items-center gap-4 px-4 py-2.5" :class="{ 'opacity-60': c.policy === 'off' }">
                    <div class="min-w-0 flex-1">
                      <p class="flex items-center gap-2 truncate font-medium">
                        {{ c.name }}
                        <UBadge v-if="!c.running" size="sm" color="neutral" variant="subtle" :label="t('updates.containers.stopped')" />
                        <UBadge v-if="held.has(c.image)" size="sm" color="warning" variant="subtle" :label="t('updates.containers.held')" />
                      </p>
                      <p class="truncate font-mono text-xs text-muted">{{ c.image }}</p>
                    </div>
                    <UButton v-if="held.has(c.image) && canManage" size="sm" color="neutral" variant="ghost" icon="i-lucide-rotate-ccw" :label="t('updates.containers.retry')" @click="release(c.image)" />
                    <UTooltip v-if="c.source === 'label'" :text="t('updates.containers.byLabel')">
                      <UBadge color="neutral" variant="outline" icon="i-lucide-tag" :label="t(`updates.policy.${c.policy}`)" />
                    </UTooltip>
                    <UTooltip v-else-if="c.own" :text="t('updates.containers.own')">
                      <UBadge color="neutral" variant="outline" icon="i-lucide-info" :label="t('updates.policy.notify')" />
                    </UTooltip>
                    <USelect
                      v-else
                      :model-value="ruleOf(`container:${c.name}`)"
                      :items="itemsFor(inheritLabel(c.stack))"
                      size="sm"
                      class="w-56"
                      :loading="savingRule === `container:${c.name}`"
                      :disabled="!canManage"
                      :aria-label="t('updates.containers.policyFor', { name: c.name })"
                      @update:model-value="(v) => setRule(`container:${c.name}`, String(v))"
                    />
                  </li>
                </ul>
              </template>
            </div>
            <p class="mt-2 text-xs text-dimmed">{{ t('updates.containers.labelHint') }}</p>
          </section>

          <!-- History -->
          <section id="update-history">
            <h2 class="mb-3 font-semibold">{{ t('updates.history.title') }}</h2>
            <div v-if="!history.data.value?.entries.length" class="rounded-xl border border-dashed border-default py-10 text-center text-sm text-muted">
              {{ t('updates.history.empty') }}
            </div>
            <ul v-else class="divide-y divide-default overflow-hidden rounded-xl border border-default">
              <li v-for="e in history.data.value.entries.slice(0, 50)" :key="e.seq" class="flex items-start gap-3 px-4 py-3">
                <UIcon :name="entryLook(e.kind).icon" class="mt-0.5 size-4 shrink-0" :class="entryLook(e.kind).color" />
                <div class="min-w-0 flex-1">
                  <p class="text-sm">
                    <span class="font-medium">{{ t(`updates.history.kind.${e.kind}`) }}</span>
                    <span class="font-mono text-xs text-muted"> · {{ e.image }}</span>
                  </p>
                  <p class="text-sm text-muted">{{ e.containers.join(', ') }}<template v-if="entryText(e)"> — {{ entryText(e) }}</template></p>
                </div>
                <span class="shrink-0 text-xs text-dimmed">{{ relativeTime(e.t * 1000) }}</span>
              </li>
            </ul>
          </section>

          <!-- Notifications -->
          <section v-if="alerts" class="rounded-xl border border-default px-5 py-4">
            <h2 class="font-semibold">{{ t('updates.alerts.title') }}</h2>
            <p class="mt-0.5 text-sm text-muted">{{ t('updates.alerts.intro') }}</p>
            <div v-if="!notifiers.length" class="mt-3 text-sm">
              {{ t('updates.alerts.none') }}
              <ULink to="/monitors" class="font-medium text-primary">{{ t('updates.alerts.setUp') }}</ULink>
            </div>
            <div v-else class="mt-4 flex flex-wrap gap-x-10 gap-y-4">
              <div class="space-y-2">
                <p class="text-xs font-medium text-muted uppercase">{{ t('updates.alerts.channels') }}</p>
                <UCheckbox
                  v-for="n in notifiers"
                  :key="n.id"
                  :model-value="alerts.notifiers.includes(n.id!)"
                  :label="n.name"
                  @update:model-value="(v) => toggleNotifier(n.id!, !!v)"
                />
              </div>
              <div class="space-y-2">
                <p class="text-xs font-medium text-muted uppercase">{{ t('updates.alerts.events') }}</p>
                <UCheckbox v-model="alerts.available" :label="t('updates.alerts.available')" @update:model-value="saveAlerts" />
                <UCheckbox v-model="alerts.updated" :label="t('updates.alerts.updated')" @update:model-value="saveAlerts" />
                <UCheckbox v-model="alerts.problems" :label="t('updates.alerts.problems')" @update:model-value="saveAlerts" />
              </div>
            </div>
          </section>
        </template>
      </div>

      <JobModal v-model:open="runner.open.value" :node="node" :job="runner.job.value" @finished="runner.finished" />
    </template>
  </UDashboardPanel>
</template>
