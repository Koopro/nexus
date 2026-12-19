<script setup lang="ts">
/** Device alerts: what is wrong right now, the rules that decide it, and recent history. */
const { t } = useI18n()
const toast = useToast()
const { data, refresh } = useAlerts()
const { error, loading, refresh: poll } = usePolling(refresh, 15000)
const { nodes } = useNodes()
const notifiers = ref<Notifier[]>([])
const now = ref(Date.now())
let clock: ReturnType<typeof setInterval> | undefined
onMounted(() => (clock = setInterval(() => (now.value = Date.now()), 30000)))
onBeforeUnmount(() => clearInterval(clock))

onMounted(async () => {
  notifiers.value = await api<Notifier[]>('/api/notifiers').catch(() => [])
})

const active = computed(() => data.value?.active ?? [])
const rules = computed(() => data.value?.rules ?? [])
const events = computed(() => data.value?.events ?? [])

const unit = (m: AlertMetric) => (m === 'temperature' ? '°C' : '%')
function value(m: AlertMetric, v: number) {
  return hasThreshold(m) ? `${formatNumber(v)}${m === 'temperature' ? ' °C' : ' %'}` : ''
}
function headline(metric: AlertMetric, subject: string, firing: boolean) {
  return t(`alerts.${firing ? 'firing' : 'resolved'}.${metric}`, { subject })
}
function ruleTitle(r: AlertRule) {
  return hasThreshold(r.metric)
    ? t(`alerts.rule.${r.metric}`, { n: formatNumber(r.threshold), unit: unit(r.metric) })
    : t(`alerts.rule.${r.metric}`)
}
function ruleScope(r: AlertRule) {
  const parts: string[] = []
  parts.push(
    r.machines.length
      ? r.machines.map((id) => nodes.value.find((n) => n.id === id)?.name ?? id).join(', ')
      : t('alerts.allMachines'),
  )
  if (r.filter) parts.push(r.filter)
  parts.push(r.for_secs ? t('alerts.forMinutes', { n: formatNumber(r.for_secs / 60, r.for_secs % 60 ? 1 : 0) }) : t('alerts.immediately'))
  const names = r.notifiers.map((id) => notifiers.value.find((n) => n.id === id)?.name).filter(Boolean)
  parts.push(names.length ? names.join(', ') : t('alerts.panelOnly'))
  return parts.join(' · ')
}
function ago(unix: number) {
  return relativeTime(unix * 1000, now.value)
}

const open = ref(false)
const editing = ref<AlertRule | null>(null)
function edit(r?: AlertRule) {
  editing.value = r ?? null
  open.value = true
}
async function saved() {
  open.value = false
  await poll()
}
async function toggle(r: AlertRule, enabled: boolean) {
  try {
    await api(`/api/alerts/rules/${r.id}`, { method: 'PUT', body: { ...r, enabled } })
    await poll()
  } catch (e) {
    toast.add({ title: t('alerts.saveFailed'), description: apiError(e), color: 'error' })
  }
}
const removing = ref<string | null>(null)
async function remove(id: string) {
  try {
    await api(`/api/alerts/rules/${id}`, { method: 'DELETE' })
    await poll()
  } catch (e) {
    toast.add({ title: t('uptime.deleteFailed'), description: apiError(e), color: 'error' })
  } finally {
    removing.value = null
  }
}
</script>

<template>
  <UDashboardPanel id="alerts">
    <template #header>
      <UDashboardNavbar :title="t('alerts.title')">
        <template #leading><UDashboardSidebarCollapse /></template>
        <template #right>
          <UButton icon="i-lucide-plus" :label="t('alerts.add')" @click="edit()" />
        </template>
      </UDashboardNavbar>
    </template>

    <template #body>
      <div class="mx-auto w-full max-w-5xl space-y-8 py-2">
        <section>
          <div class="flex items-center gap-2.5">
            <StatusDot :status="!data ? 'loading' : active.length ? 'error' : 'ok'" :live="true" />
            <h1 class="text-2xl font-semibold tracking-tight">
              {{ !data ? t('common.loading') : active.length ? t('alerts.headline.active', active.length) : t('alerts.headline.calm') }}
            </h1>
          </div>
          <p class="mt-1 text-muted">{{ t('alerts.intro', { n: data?.interval ?? 30 }) }}</p>

          <UAlert v-if="error && !loading" class="mt-5" color="error" variant="subtle" icon="i-lucide-circle-x" :title="t('alerts.loadFailed')" :description="error" />

          <ul v-if="active.length" class="mt-5 divide-y divide-default overflow-hidden rounded-xl border border-error/40">
            <li v-for="a in active" :key="`${a.rule}-${a.machine}-${a.subject}`" class="flex items-center gap-3 px-4 py-3">
              <UIcon :name="metricIcon(a.metric)" class="size-5 shrink-0 text-error" />
              <div class="min-w-0 flex-1">
                <p class="truncate font-medium">
                  <NuxtLink :to="`/nodes/${a.machine}`" class="hover:underline">{{ a.machine_name }}</NuxtLink>
                  · {{ headline(a.metric, a.subject, true) }}
                </p>
                <p class="truncate text-xs text-muted">{{ t('alerts.since', { when: ago(a.since) }) }}</p>
              </div>
              <span v-if="hasThreshold(a.metric)" class="num text-sm font-medium text-error">{{ value(a.metric, a.value) }}</span>
            </li>
          </ul>
        </section>

        <section>
          <h2 class="text-sm font-medium text-muted">{{ t('alerts.rules') }}</h2>
          <ul v-if="rules.length" class="mt-2 divide-y divide-default overflow-hidden rounded-xl border border-default">
            <li v-for="r in rules" :key="r.id" class="flex items-center gap-3 px-4 py-3" :class="r.enabled ? '' : 'opacity-60'">
              <UIcon :name="metricIcon(r.metric)" class="size-5 shrink-0 text-muted" />
              <button type="button" class="min-w-0 flex-1 text-left" @click="edit(r)">
                <p class="truncate font-medium">{{ ruleTitle(r) }}</p>
                <p class="truncate text-xs text-muted">{{ ruleScope(r) }}</p>
              </button>
              <USwitch :model-value="r.enabled" :aria-label="t('alerts.form.enabled')" @update:model-value="(v: boolean) => toggle(r, v)" />
              <UButton icon="i-lucide-pencil" color="neutral" variant="ghost" size="sm" :aria-label="t('common.edit')" @click="edit(r)" />
              <UPopover :open="removing === r.id" @update:open="(o: boolean) => (removing = o ? r.id! : null)">
                <UButton icon="i-lucide-trash-2" color="neutral" variant="ghost" size="sm" :aria-label="t('common.delete')" />
                <template #content>
                  <div class="flex items-center gap-2 p-2">
                    <span class="text-sm">{{ t('alerts.confirmDelete') }}</span>
                    <UButton color="error" size="sm" :label="t('common.delete')" @click="remove(r.id!)" />
                  </div>
                </template>
              </UPopover>
            </li>
          </ul>
          <div v-else-if="data" class="mt-2 rounded-xl border border-dashed border-default px-6 py-10 text-center">
            <UIcon name="i-lucide-bell-ring" class="size-8 text-dimmed" />
            <p class="mt-3 font-medium">{{ t('alerts.empty.title') }}</p>
            <p class="mx-auto mt-1 max-w-md text-sm text-muted">{{ t('alerts.empty.text') }}</p>
            <UButton class="mt-4" icon="i-lucide-plus" :label="t('alerts.add')" @click="edit()" />
          </div>
          <p v-if="rules.length && !notifiers.length" class="mt-2 text-sm text-muted">
            {{ t('alerts.noChannelsHint') }}
            <NuxtLink to="/monitors?tab=notifications" class="text-primary underline">{{ t('alerts.form.addChannel') }}</NuxtLink>
          </p>
        </section>

        <section v-if="events.length" id="alert-history">
          <h2 class="text-sm font-medium text-muted">{{ t('alerts.history') }}</h2>
          <ul class="mt-2 divide-y divide-default overflow-hidden rounded-xl border border-default text-sm">
            <li v-for="(e, i) in events" :key="i" class="flex items-center gap-3 px-4 py-2">
              <StatusDot :status="e.firing ? 'error' : 'ok'" />
              <span class="min-w-0 flex-1 truncate">
                <span class="font-medium">{{ e.machine_name }}</span> · {{ headline(e.metric, e.subject, e.firing) }}
              </span>
              <span class="shrink-0 text-xs text-muted" :title="new Date(e.time * 1000).toLocaleString()">{{ ago(e.time) }}</span>
            </li>
          </ul>
        </section>
      </div>

      <UModal v-model:open="open" :title="editing ? t('alerts.edit') : t('alerts.add')" :ui="{ content: 'sm:max-w-xl' }">
        <template #body>
          <AlertRuleForm :rule="editing" :notifiers="notifiers" @saved="saved" @cancel="open = false" />
        </template>
      </UModal>
    </template>
  </UDashboardPanel>
</template>
