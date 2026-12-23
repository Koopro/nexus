<script setup lang="ts">
/** systemd services of one machine. Only there when nexus.toml turns them on. */
interface Service { name: string; active: string; sub: string; description: string; locked: boolean }
const route = useRoute()
const node = computed(() => String(route.params.node))
const { t, te } = useI18n()
const toast = useToast()
const { can } = useMe()

const services = usePolling(() => api<Service[]>(nodePath(node.value, 'services')), 15000)
const q = ref('')
const idle = ref(false)
const all = computed(() => services.data.value ?? [])
const failed = computed(() => all.value.filter((s) => s.active === 'failed').length)
const running = computed(() => all.value.filter((s) => s.active === 'active').length)
const shown = computed(() => {
  const term = q.value.trim().toLowerCase()
  return all.value
    .filter((s) => (term ? `${s.name} ${s.description}`.toLowerCase().includes(term) : idle.value || s.active !== 'inactive'))
    .sort((a, b) => Number(b.active === 'failed') - Number(a.active === 'failed') || a.name.localeCompare(b.name))
})
const tone = (s: Service) => (s.active === 'failed' ? 'error' : s.active === 'active' ? 'ok' : s.active === 'inactive' ? 'idle' : 'warning')
const word = (s: Service) => (te(`services.state.${s.active}`) ? t(`services.state.${s.active}`) : s.active)

const target = ref<Service | null>(null)
const busy = ref(false)
async function restart() {
  if (!target.value) return
  const name = target.value.name
  busy.value = true
  try {
    await api(nodePath(node.value, `services/${encodeURIComponent(name)}/restart`), { method: 'POST' })
    toast.add({ title: t('services.restarted', { name }), color: 'success', icon: 'i-lucide-circle-check' })
  } catch (e) {
    toast.add({ title: t('services.failed', { name }), description: apiError(e), color: 'error' })
  } finally {
    busy.value = false
    target.value = null
    services.refresh()
  }
}
</script>

<template>
  <UDashboardPanel :id="`services-${node}`">
    <template #header><NodeShell :node="node" /></template>
    <template #body>
      <div class="mx-auto w-full max-w-5xl space-y-5">
        <UAlert v-if="services.error.value" color="error" variant="subtle" icon="i-lucide-circle-alert" :title="services.error.value" />
        <template v-if="services.data.value">
          <div>
            <div class="flex items-center gap-2.5">
              <StatusDot :status="failed ? 'error' : 'ok'" :live="true" />
              <h2 class="text-2xl font-semibold tracking-tight">{{ failed ? t('services.someFailed', failed) : t('services.fine') }}</h2>
            </div>
            <p class="mt-1 text-muted">{{ t('services.count', { n: running, total: all.length }) }}</p>
          </div>
          <div class="flex flex-wrap items-center gap-x-5 gap-y-3">
            <UInput v-model="q" icon="i-lucide-search" :placeholder="t('docker.filter')" :aria-label="t('docker.filter')" class="w-full sm:w-64" />
            <USwitch v-model="idle" :label="t('services.showIdle')" />
          </div>
          <ul v-if="shown.length" class="divide-y divide-default rounded-xl border border-default">
            <li v-for="s in shown" :key="s.name" class="flex items-center gap-3 px-4 py-2.5">
              <StatusDot :status="tone(s)" :label="word(s)" />
              <div class="min-w-0 flex-1">
                <p class="truncate font-mono text-[13px] font-medium">{{ s.name }}</p>
                <p class="truncate text-sm text-muted">{{ s.description }}</p>
              </div>
              <span class="text-sm max-sm:hidden" :class="s.active === 'failed' ? 'text-error' : 'text-muted'">{{ word(s) }}</span>
              <UButton v-if="can('operator') && !s.locked" size="sm" color="neutral" variant="ghost" icon="i-lucide-rotate-cw" :aria-label="t('services.restart', { name: s.name })" @click="target = s" />
            </li>
          </ul>
          <p v-else class="rounded-xl border border-dashed border-default px-4 py-8 text-center text-sm text-muted">{{ t('docker.noMatch') }}</p>
        </template>
        <USkeleton v-else-if="services.loading.value" class="h-64 rounded-xl" />
      </div>
      <UModal :open="!!target" :title="t('services.confirm', { name: target?.name ?? '' })" @update:open="(o) => o || (target = null)">
        <template #body><p class="text-sm text-muted">{{ t('services.confirmText') }}</p></template>
        <template #footer>
          <div class="flex w-full justify-end gap-2">
            <UButton color="neutral" variant="ghost" :label="t('common.cancel')" @click="target = null" />
            <UButton :loading="busy" :label="t('services.restartNow')" @click="restart" />
          </div>
        </template>
      </UModal>
    </template>
  </UDashboardPanel>
</template>
