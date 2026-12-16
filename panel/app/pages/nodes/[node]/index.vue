<script setup lang="ts">
import type { HistoryPoint, Snapshot } from '~/composables/types'

const route = useRoute()
const node = computed(() => String(route.params.node))
const { nodes } = useNodes()
const entry = computed(() => nodes.value.find((n) => n.id === node.value))
const { info } = useNodeInfo(node)
const toast = useToast()

const sys = usePolling(() => api<Snapshot>(nodePath(node.value, 'system')), 2000)
const hist = usePolling(() => api<HistoryPoint[]>(nodePath(node.value, 'system/history')), 4000)

const s = computed(() => sys.data.value)
const h = computed(() => hist.data.value ?? [])
const times = computed(() => h.value.map((p) => p.t))
const memPct = computed(() => (s.value ? percentOf(s.value.memory.used, s.value.memory.total) : 0))
const rx = computed(() => s.value?.networks.reduce((a, n) => a + n.rx_rate, 0) ?? 0)
const tx = computed(() => s.value?.networks.reduce((a, n) => a + n.tx_rate, 0) ?? 0)
const hottest = computed(() => {
  const t = s.value?.temperatures ?? []
  return t.length ? t.reduce((a, b) => (b.celsius > a.celsius ? b : a)) : null
})

const powerAction = ref<'reboot' | 'shutdown' | null>(null)
const powerBusy = ref(false)
async function runPower() {
  if (!powerAction.value) return
  powerBusy.value = true
  try {
    await api(nodePath(node.value, `power/${powerAction.value}`), { method: 'POST' })
    toast.add({ title: `${powerAction.value === 'reboot' ? 'Rebooting' : 'Shutting down'} ${entry.value?.name ?? node.value}`, color: 'warning' })
  } catch (e) {
    toast.add({ title: 'Power action failed', description: apiError(e), color: 'error' })
  } finally {
    powerBusy.value = false
    powerAction.value = null
  }
}

const powerItems = computed(() => [
  [
    { label: 'Reboot', icon: 'i-lucide-rotate-ccw', onSelect: (): void => { powerAction.value = 'reboot' } },
    { label: 'Shut down', icon: 'i-lucide-power', color: 'error' as const, onSelect: (): void => { powerAction.value = 'shutdown' } },
  ],
])
</script>

<template>
  <UDashboardPanel :id="`node-${node}`">
    <template #header>
      <UDashboardNavbar :title="entry?.name ?? node">
        <template #leading><UDashboardSidebarCollapse /></template>
        <template #right>
          <UButton :to="`/nodes/${node}/containers`" icon="i-lucide-container" label="Containers" color="neutral" variant="outline" />
          <UButton :to="`/nodes/${node}/terminal`" icon="i-lucide-square-terminal" label="Terminal" color="neutral" variant="outline" />
          <UDropdownMenu v-if="info?.features.power" :items="powerItems">
            <UButton icon="i-lucide-power" color="neutral" variant="outline" aria-label="Power" />
          </UDropdownMenu>
        </template>
      </UDashboardNavbar>
    </template>

    <template #body>
      <UAlert v-if="sys.error.value" color="error" variant="subtle" icon="i-lucide-wifi-off" title="Node unreachable" :description="sys.error.value" />

      <template v-if="s">
        <p class="text-sm text-muted">
          {{ s.hostname }} · {{ s.os }} · kernel {{ s.kernel }} · {{ s.arch }}
          <template v-if="info?.docker"> · Docker {{ info.docker.version }}</template>
        </p>

        <div class="grid gap-4 sm:grid-cols-2 xl:grid-cols-4">
          <StatCard title="CPU" icon="i-lucide-cpu" :value="formatPercent(s.cpu.usage)" :sub="`${s.cpu.cores} cores · ${s.cpu.brand}`" />
          <StatCard title="Memory" icon="i-lucide-memory-stick" :value="formatPercent(memPct)" :sub="`${formatBytes(s.memory.used)} of ${formatBytes(s.memory.total)}`" />
          <StatCard title="Network" icon="i-lucide-arrow-down-up" :value="formatRate(rx + tx)" :sub="`↓ ${formatRate(rx)} · ↑ ${formatRate(tx)}`" />
          <StatCard
            title="Uptime"
            icon="i-lucide-clock"
            :value="formatUptime(s.uptime_secs)"
            :sub="`Load ${s.load.map((l) => l.toFixed(2)).join(' / ')}${hottest ? ` · ${hottest.celsius.toFixed(0)}°C` : ''}`"
          />
        </div>

        <div class="grid gap-4 lg:grid-cols-3">
          <UCard>
            <template #header><h3 class="text-sm font-medium">CPU usage</h3></template>
            <TimeChart :times="times" :series="[{ label: 'CPU', values: h.map((p) => p.cpu), color: 'var(--ui-primary)' }]" :max="100" :format="(v) => formatPercent(v)" />
          </UCard>
          <UCard>
            <template #header><h3 class="text-sm font-medium">Memory usage</h3></template>
            <TimeChart :times="times" :series="[{ label: 'Memory', values: h.map((p) => p.mem), color: 'var(--ui-primary)' }]" :max="100" :format="(v) => formatPercent(v)" />
          </UCard>
          <UCard>
            <template #header><h3 class="text-sm font-medium">Network throughput</h3></template>
            <TimeChart
              :times="times"
              :series="[
                { label: 'Download', values: h.map((p) => p.rx), color: 'var(--ui-primary)' },
                { label: 'Upload', values: h.map((p) => p.tx), color: 'var(--ui-info)' },
              ]"
              :height="100"
              :format="formatRate"
            />
          </UCard>
        </div>

        <div class="grid gap-4 lg:grid-cols-2">
          <UCard>
            <template #header><h3 class="text-sm font-medium">Disks</h3></template>
            <div class="space-y-4">
              <UsageBar
                v-for="d in s.disks"
                :key="d.name + d.mount"
                :label="`${d.mount} (${d.fs})`"
                :value="percentOf(d.total - d.available, d.total)"
                :detail="`${formatBytes(d.total - d.available)} / ${formatBytes(d.total)}`"
              />
              <p v-if="!s.disks.length" class="text-sm text-muted">No disks reported.</p>
            </div>
          </UCard>

          <UCard>
            <template #header><h3 class="text-sm font-medium">CPU cores</h3></template>
            <div class="grid grid-cols-2 gap-x-6 gap-y-3 sm:grid-cols-4">
              <UsageBar v-for="(c, i) in s.cpu.per_core" :key="i" :label="`#${i}`" :value="c" />
            </div>
          </UCard>

          <UCard>
            <template #header><h3 class="text-sm font-medium">Interfaces</h3></template>
            <table class="w-full text-sm">
              <thead class="text-left text-muted">
                <tr><th class="pb-2 font-normal">Interface</th><th class="pb-2 font-normal text-right">Down</th><th class="pb-2 font-normal text-right">Up</th><th class="pb-2 font-normal text-right">Total ↓/↑</th></tr>
              </thead>
              <tbody class="tabular-nums">
                <tr v-for="n in s.networks" :key="n.interface" class="border-t border-default">
                  <td class="py-1.5 font-mono">{{ n.interface }}</td>
                  <td class="text-right">{{ formatRate(n.rx_rate) }}</td>
                  <td class="text-right">{{ formatRate(n.tx_rate) }}</td>
                  <td class="text-right text-muted">{{ formatBytes(n.rx_total) }} / {{ formatBytes(n.tx_total) }}</td>
                </tr>
              </tbody>
            </table>
          </UCard>

          <UCard v-if="s.temperatures.length">
            <template #header><h3 class="text-sm font-medium">Temperatures</h3></template>
            <ul class="grid grid-cols-2 gap-2 text-sm">
              <li v-for="t in s.temperatures" :key="t.label" class="flex justify-between gap-2">
                <span class="truncate text-muted">{{ t.label }}</span>
                <span class="tabular-nums" :class="t.celsius >= 80 ? 'text-error' : t.celsius >= 65 ? 'text-warning' : ''">{{ t.celsius.toFixed(0) }}°C</span>
              </li>
            </ul>
          </UCard>
        </div>
      </template>
      <USkeleton v-else-if="sys.loading.value" class="h-64 w-full" />

      <UModal :open="!!powerAction" :title="powerAction === 'reboot' ? 'Reboot this machine?' : 'Shut down this machine?'" @update:open="(o) => { if (!o) powerAction = null }">
        <template #body>
          <p class="text-sm">
            <strong>{{ entry?.name ?? node }}</strong> will {{ powerAction === 'reboot' ? 'restart' : 'power off' }} in about a second.
            <template v-if="powerAction === 'shutdown'"> You will need physical access to turn it back on.</template>
            <template v-if="entry?.local"> This is the hub, so the panel goes offline too.</template>
          </p>
        </template>
        <template #footer>
          <div class="flex w-full justify-end gap-2">
            <UButton color="neutral" variant="ghost" label="Cancel" @click="powerAction = null" />
            <UButton color="error" :loading="powerBusy" :label="powerAction === 'reboot' ? 'Reboot' : 'Shut down'" @click="runPower" />
          </div>
        </template>
      </UModal>
    </template>
  </UDashboardPanel>
</template>
