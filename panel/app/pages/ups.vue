<script setup lang="ts">
/** A UPS read from a NUT server, and which machines go down in what order in a power cut. */
interface Reading { status: string; charge: number | null; runtime: number | null; load: number | null; model: string }
interface Settings {
  enabled: boolean; host: string; port: number; ups: string; username: string; password: string
  minutes: number; charge: number; machines: string[]; notifiers: string[]
}
interface UpsState { settings: Settings; reading: Reading | null; error: string | null; checked: number | null; battery_since: number | null; power: boolean }
definePageMeta({ role: 'admin' })

const { t } = useI18n()
const toast = useToast()
const { nodes } = useNodes()
const form = ref<Settings | null>(null)
const state = usePolling(async () => {
  const s = await api<UpsState>('/api/ups')
  // Only the first answer fills the form, so polling never undoes typing.
  form.value ??= JSON.parse(JSON.stringify(s.settings))
  return s
}, 10000)
const s = computed(() => state.data.value)
const notifiers = ref<Notifier[]>([])
onMounted(async () => (notifiers.value = await api<Notifier[]>('/api/notifiers').catch(() => [])))
const notifierItems = computed(() => notifiers.value.map((n) => ({ value: n.id!, label: n.name })))

function battery(r: Reading) {
  return [
    r.charge != null ? t('ups.charge', { pct: formatPercent(r.charge) }) : '',
    r.runtime != null ? t('ups.left', { time: formatUptime(r.runtime) }) : '',
    r.load != null ? t('ups.load', { pct: formatPercent(r.load) }) : '',
    r.model,
  ].filter(Boolean).join(' · ')
}
const headline = computed(() => {
  const x = s.value
  if (!x) return t('common.loading')
  if (!x.settings.enabled) return t('ups.off')
  if (x.error) return t('ups.unreachable')
  return !x.reading ? t('common.loading') : t(x.battery_since ? 'ups.onBattery' : 'ups.onLine')
})
const tone = computed(() => (!s.value ? 'loading' : !s.value.settings.enabled ? 'idle' : s.value.error || s.value.battery_since ? 'error' : s.value.reading ? 'ok' : 'loading'))

// The hub gives the orders, so it is always last.
const order = computed(() => {
  const f = form.value
  if (!f) return []
  const known = nodes.value.map((n) => ({ id: n.id, name: n.name, local: n.local }))
  const at = (id: string) => (id === 'local' ? 1e6 : f.machines.includes(id) ? f.machines.indexOf(id) : 1e5)
  return known.sort((a, b) => at(a.id) - at(b.id))
})
const remote = computed(() => form.value?.machines.filter((m) => m !== 'local') ?? [])
function toggle(id: string, on: boolean) {
  const f = form.value!
  f.machines = on ? [...f.machines, id] : f.machines.filter((m) => m !== id)
}
function up(id: string) {
  const list = [...remote.value]
  const i = list.indexOf(id)
  list.splice(i - 1, 2, id, list[i - 1]!)
  form.value!.machines = form.value!.machines.includes('local') ? [...list, 'local'] : list
}

const busy = ref<'test' | 'save' | null>(null)
const found = ref<Reading | null>(null)
async function run(kind: 'test' | 'save') {
  busy.value = kind
  found.value = null
  const body = form.value as unknown as Record<string, unknown>
  try {
    if (kind === 'test') found.value = (await api<{ reading: Reading }>('/api/ups/test', { method: 'POST', body })).reading
    else {
      form.value = (await api<UpsState>('/api/ups', { method: 'PUT', body })).settings
      toast.add({ title: t('ups.saved'), color: 'success', icon: 'i-lucide-circle-check', duration: 2500 })
      setTimeout(state.refresh, 1500)
    }
  } catch (e) {
    toast.add({ title: t(kind === 'test' ? 'ups.testFailed' : 'ups.saveFailed'), description: apiError(e), color: 'error' })
  } finally {
    busy.value = null
  }
}
</script>

<template>
  <UDashboardPanel id="ups">
    <template #header>
      <UDashboardNavbar :title="t('ups.title')">
        <template #leading><UDashboardSidebarCollapse /></template>
      </UDashboardNavbar>
    </template>
    <template #body>
      <div class="mx-auto w-full max-w-2xl space-y-6 py-2">
        <UAlert v-if="state.error.value && !s" color="error" variant="subtle" icon="i-lucide-circle-alert" :title="state.error.value" />
        <div role="status">
          <div class="flex items-center gap-2.5">
            <StatusDot :status="tone" :live="true" />
            <h2 class="text-2xl font-semibold tracking-tight">{{ headline }}</h2>
          </div>
          <p class="mt-1 text-muted">{{ s?.settings.enabled ? (s.error ?? (s.reading ? battery(s.reading) : '')) : t('ups.intro') }}</p>
        </div>

        <form v-if="form" class="space-y-6" @submit.prevent="run('save')">
          <USwitch v-model="form.enabled" :label="t('ups.enabled')" :description="t('ups.nut')" />
          <section class="space-y-4 rounded-xl border border-default p-4">
            <div class="grid gap-3 sm:grid-cols-[1fr_7rem_8rem]">
              <UFormField :label="t('ups.host')"><UInput v-model="form.host" class="w-full font-mono" /></UFormField>
              <UFormField label="Port"><UInputNumber v-model="form.port" :min="1" :max="65535" :format-options="{ useGrouping: false }" class="w-full" /></UFormField>
              <UFormField :label="t('ups.name')"><UInput v-model="form.ups" class="w-full font-mono" /></UFormField>
            </div>
            <div class="grid gap-3 sm:grid-cols-2">
              <UFormField :label="t('login.username')" :hint="t('uptime.form.optional')"><UInput v-model="form.username" autocomplete="off" class="w-full" /></UFormField>
              <UFormField :label="t('login.password')" :hint="t('uptime.form.optional')"><UInput v-model="form.password" type="password" autocomplete="new-password" class="w-full" /></UFormField>
            </div>
            <div class="flex flex-wrap items-center gap-3">
              <UButton color="neutral" variant="outline" icon="i-lucide-plug" :label="t('ups.test')" :loading="busy === 'test'" :disabled="!!busy" @click="run('test')" />
              <p v-if="found" class="text-sm text-success" role="status">{{ t('ups.answers', { status: found.status }) }} {{ battery(found) }}</p>
            </div>
          </section>

          <section>
            <h3 class="font-semibold">{{ t('ups.machines') }}</h3>
            <p class="mt-1 text-sm text-muted">{{ t('ups.machinesHint') }}</p>
            <ul class="mt-3 divide-y divide-default rounded-xl border border-default">
              <li v-for="m in order" :key="m.id" class="flex items-center gap-3 px-4 py-2.5">
                <UCheckbox :model-value="form.machines.includes(m.id)" :label="m.name" :description="m.local ? t(s?.power ? 'ups.hubLast' : 'ups.hubOff') : undefined" class="min-w-0 flex-1" @update:model-value="(v) => toggle(m.id, v === true)" />
                <UButton v-if="remote.indexOf(m.id) > 0" size="sm" color="neutral" variant="ghost" icon="i-lucide-arrow-up" :aria-label="t('ups.earlier', { name: m.name })" @click="up(m.id)" />
              </li>
            </ul>
            <div v-if="form.machines.length" class="mt-4 grid gap-3 sm:grid-cols-2">
              <UFormField :label="t('ups.minutes')" :help="t('ups.zero')"><UInputNumber v-model="form.minutes" :min="0" :max="240" class="w-full" /></UFormField>
              <UFormField :label="t('ups.below')" :help="t('ups.zero')"><UInputNumber v-model="form.charge" :min="0" :max="95" class="w-full" /></UFormField>
            </div>
          </section>

          <UFormField :label="t('uptime.form.notify')">
            <USelectMenu v-if="notifierItems.length" v-model="form.notifiers" :items="notifierItems" value-key="value" multiple class="w-full" :placeholder="t('uptime.form.notifyNone')" />
            <p v-else class="text-sm text-muted">{{ t('alerts.form.noChannels') }} <NuxtLink to="/monitors?tab=notifications" class="text-primary underline">{{ t('alerts.form.addChannel') }}</NuxtLink></p>
          </UFormField>
          <UButton type="submit" :label="t('common.save')" :loading="busy === 'save'" :disabled="!!busy" />
        </form>
      </div>
    </template>
  </UDashboardPanel>
</template>
