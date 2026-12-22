<script setup lang="ts">
import { groupedAlertRows } from '~/utils/alertGrouping'
import { DEFAULT_ALERT_VIEW, filterAlertRows } from '~/utils/alertSavedViews'
import type { AlertViewFilter } from '~/utils/alertSavedViews'

/** Device alerts: what is wrong right now, the rules that decide it, and recent history. */
const { t } = useI18n()
const toast = useToast()
const { data, refresh, groupDependencies } = useAlerts()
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
function refreshAlertActions() {
  void refresh().catch((e) => toast.add({ title: t('alerts.loadFailed'), description: apiError(e), color: 'error' }))
}
function toggleGrouping(group: boolean) {
  groupDependencies.value = group
  refreshAlertActions()
}
const alertKey = (a: ActiveAlert) => JSON.stringify([a.rule, a.machine, a.subject])
const rules = computed(() => data.value?.rules ?? [])
const events = computed(() => data.value?.events ?? [])
const view = ref<AlertViewFilter>({ ...DEFAULT_ALERT_VIEW })
const filtered = computed(() => filterAlertRows(active.value, events.value, view.value))
const visibleActive = computed(() => filtered.value.active)
const alertRows = computed(() => groupedAlertRows(visibleActive.value, groupDependencies.value))
const visibleEvents = computed(() => filtered.value.history)
const localFilter = computed(() => Boolean(view.value.machine) || view.value.status !== 'all')

function value(m: AlertMetric, v: number) {
  return !hasThreshold(m) ? '' : m === 'temperature' ? `${formatNumber(v)} °C` : formatPercent(v)
}
function headline(metric: AlertMetric, subject: string, firing: boolean) {
  return t(`alerts.${firing ? 'firing' : 'resolved'}.${metric}`, { subject })
}
function ruleTitle(r: AlertRule) {
  return hasThreshold(r.metric)
    ? t(`alerts.rule.${r.metric}`, { value: value(r.metric, r.threshold) })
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
            <h2 class="text-2xl font-semibold tracking-tight">
              {{ !data ? t('common.loading') : active.length ? t('alerts.headline.active', active.length) : t('alerts.headline.calm') }}
            </h2>
          </div>
          <p class="mt-1 text-muted">{{ t('alerts.intro', { n: data?.interval ?? 30 }) }}</p>

          <UAlert v-if="error && !loading" class="mt-5" color="error" variant="subtle" icon="i-lucide-circle-x" :title="t('alerts.loadFailed')" :description="error" />

          <!-- Nothing to filter until something has happened. -->
          <AlertsSavedViews v-if="active.length || events.length || localFilter" v-model="view" :machines="nodes" class="mt-5" />
          <p v-if="data && localFilter && !visibleActive.length && !visibleEvents.length" class="mt-4 text-sm text-muted">
            {{ t('alertViews.empty') }}
          </p>
          <div v-if="active.length || groupDependencies" class="mt-4 flex flex-wrap items-center justify-between gap-2">
            <USwitch :model-value="groupDependencies" :label="t('alerts.grouping.toggle')" @update:model-value="toggleGrouping" />
            <p v-if="groupDependencies" class="text-xs text-muted">{{ t('alerts.grouping.hint') }}</p>
          </div>
          <ul v-if="alertRows.length" class="mt-3 divide-y divide-default overflow-hidden rounded-xl border border-error/40">
            <li v-for="row in alertRows" :key="alertKey(row.alert)">
              <div class="flex items-center gap-3 px-4 py-3">
                <UIcon :name="metricIcon(row.alert.metric)" class="size-5 shrink-0 text-error" />
                <div class="min-w-0 flex-1">
                  <p class="break-words font-medium">
                    <NuxtLink :to="`/nodes/${row.alert.machine}`" class="hover:underline">{{ row.alert.machine_name }}</NuxtLink>
                    · {{ headline(row.alert.metric, row.alert.subject, true) }}
                  </p>
                  <p class="truncate text-xs text-muted">{{ t('alerts.since', { when: ago(row.alert.since) }) }}</p>
                  <AlertAcknowledgment :alert="row.alert" @changed="refreshAlertActions" />
                </div>
                <span v-if="hasThreshold(row.alert.metric)" class="num text-sm font-medium text-error">{{ value(row.alert.metric, row.alert.value) }}</span>
              </div>
              <div v-if="row.children.length" class="border-t border-default bg-elevated/30 px-4 py-3 sm:pl-12">
                <p class="mb-2 flex items-center gap-2 text-xs font-medium text-muted">
                  <UIcon name="i-lucide-git-branch" class="size-4 shrink-0" />
                  {{ t('alerts.grouping.related', row.children.length) }}
                </p>
                <ul class="space-y-2 border-l border-accented pl-3">
                  <li v-for="child in row.children" :key="alertKey(child)" class="text-sm break-words">
                    <NuxtLink :to="`/nodes/${child.machine}/containers`" class="font-medium underline-offset-2 hover:underline">{{ child.machine_name }}</NuxtLink>
                    · {{ headline(child.metric, child.subject, true) }}
                    <p class="text-xs text-muted">{{ t('alerts.since', { when: ago(child.since) }) }}</p>
                    <AlertAcknowledgment :alert="child" @changed="refreshAlertActions" />
                  </li>
                </ul>
              </div>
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

        <WeeklyReport :notifiers="notifiers" />

        <section v-if="visibleEvents.length" id="alert-history">
          <h2 class="text-sm font-medium text-muted">{{ t('alerts.history') }}</h2>
          <ul class="mt-2 divide-y divide-default overflow-hidden rounded-xl border border-default text-sm">
            <li v-for="(e, i) in visibleEvents" :key="i" class="flex items-center gap-3 px-4 py-2">
              <StatusDot :status="e.metric === 'newdevice' ? 'warning' : e.firing ? 'error' : 'ok'" />
              <span class="min-w-0 flex-1 truncate">
                <span class="font-medium">{{ e.machine_name }}</span> · {{ headline(e.metric, e.subject, e.firing) }}
              </span>
              <span class="shrink-0 text-xs text-muted" :title="dateTime(e.time)">{{ ago(e.time) }}</span>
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
