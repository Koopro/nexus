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
// Interfaces that never moved a byte (ifb, dummy, unused NICs) are noise.
const nets = computed(() => (s.value?.networks ?? []).filter((n) => n.rx_total + n.tx_total > 0))
const temps = computed(() => [...(s.value?.temperatures ?? [])].sort((a, b) => b.celsius - a.celsius).slice(0, 6))
const disks = computed(() =>
  [...(s.value?.disks ?? [])].sort((a, b) => (a.mount === '/' ? -1 : b.mount === '/' ? 1 : b.total - a.total)),
)

const powerAction = ref<'reboot' | 'shutdown' | null>(null)
const powerBusy = ref(false)
async function runPower() {
  if (!powerAction.value) return
  powerBusy.value = true
  try {
    await api(nodePath(node.value, `power/${powerAction.value}`), { method: 'POST' })
    toast.add({
      title: `${powerAction.value === 'reboot' ? 'Rebooting' : 'Shutting down'} ${entry.value?.name ?? node.value}`,
      description: powerAction.value === 'reboot' ? 'It should be back in a minute or two.' : undefined,
      color: 'warning',
      icon: 'i-lucide-power',
    })
  } catch (e) {
    toast.add({ title: 'Power action failed', description: apiError(e), color: 'error' })
  } finally {
    powerBusy.value = false
    powerAction.value = null
  }
}
const powerItems = computed(() => [
  [
    { label: 'Reboot…', icon: 'i-lucide-rotate-ccw', onSelect: (): void => { powerAction.value = 'reboot' } },
    { label: 'Shut down…', icon: 'i-lucide-power', color: 'error' as const, onSelect: (): void => { powerAction.value = 'shutdown' } },
  ],
])
</script>

<template>
  <UDashboardPanel :id="`node-${node}`">
    <template #header>
      <NodeShell :node="node">
        <template #right>
          <UDropdownMenu v-if="info?.features.power" :items="powerItems" :content="{ align: 'end' }">
            <UButton icon="i-lucide-power" label="Power" color="neutral" variant="ghost" />
          </UDropdownMenu>
        </template>
      </NodeShell>
    </template>

    <template #body>
      <div class="mx-auto w-full max-w-7xl space-y-4">
        <UAlert v-if="sys.error.value" color="error" variant="subtle" icon="i-lucide-wifi-off" title="Can't reach this machine" :description="sys.error.value" />

        <template v-if="s">
          <div class="grid gap-4 lg:grid-cols-3">
            <MetricTile label="CPU" :value="formatPercent(s.cpu.usage)" :sub="`${s.cpu.cores} cores · load ${s.load[0].toFixed(2)}`" :tone="usageColor(s.cpu.usage)">
              <TimeChart :times="times" :series="[{ label: 'CPU', values: h.map((p) => p.cpu), color: 'var(--ui-primary)' }]" :max="100" :height="72" :format="(v) => formatPercent(v)" />
            </MetricTile>
            <MetricTile label="Memory" :value="formatPercent(memPct)" :sub="`${formatBytes(s.memory.used)} of ${formatBytes(s.memory.total)}`" :tone="usageColor(memPct)">
              <TimeChart :times="times" :series="[{ label: 'Memory', values: h.map((p) => p.mem), color: 'var(--ui-primary)' }]" :max="100" :height="72" :format="(v) => formatPercent(v)" />
            </MetricTile>
            <MetricTile label="Network" :value="formatRate(rx + tx)" :sub="`↓ ${formatRate(rx)}   ↑ ${formatRate(tx)}`">
              <TimeChart
                :times="times"
                :series="[
                  { label: 'Download', values: h.map((p) => p.rx), color: 'var(--ui-primary)' },
                  { label: 'Upload', values: h.map((p) => p.tx), color: 'var(--ui-info)' },
                ]"
                :height="72"
                :format="formatRate"
              />
            </MetricTile>
          </div>

          <div class="grid gap-4 lg:grid-cols-5">
            <section class="rounded-xl border border-default bg-default p-5 lg:col-span-3">
              <h2 class="text-sm font-medium">Storage</h2>
              <div class="mt-4 space-y-4">
                <Meter
                  v-for="d in disks"
                  :key="d.name + d.mount"
                  size="lg"
                  :label="d.mount"
                  :value="percentOf(d.total - d.available, d.total)"
                  :detail="`${formatBytes(d.available)} free of ${formatBytes(d.total)} · ${d.fs}`"
                />
                <p v-if="!disks.length" class="text-sm text-muted">No disks reported.</p>
              </div>

              <h2 class="mt-8 text-sm font-medium">Network interfaces</h2>
              <table class="mt-2 w-full text-sm">
                <tbody class="num">
                  <tr v-for="n in nets" :key="n.interface" class="border-t border-default first:border-0">
                    <td class="py-2 font-mono text-[13px]">{{ n.interface }}</td>
                    <td class="py-2 text-right">↓ {{ formatRate(n.rx_rate) }}</td>
                    <td class="py-2 text-right">↑ {{ formatRate(n.tx_rate) }}</td>
                    <td class="hidden py-2 text-right text-dimmed sm:table-cell">{{ formatBytes(n.rx_total) }} / {{ formatBytes(n.tx_total) }} total</td>
                  </tr>
                </tbody>
              </table>
            </section>

            <section class="rounded-xl border border-default bg-default p-5 lg:col-span-2">
              <h2 class="text-sm font-medium">System</h2>
              <dl class="mt-4 grid grid-cols-[7rem_1fr] gap-x-4 gap-y-2.5 text-sm">
                <dt class="text-muted">Host</dt><dd class="truncate font-mono text-[13px]">{{ s.hostname }}</dd>
                <dt class="text-muted">Uptime</dt><dd class="num">{{ formatUptime(s.uptime_secs) }}</dd>
                <dt class="text-muted">Load</dt><dd class="num">{{ s.load.map((l) => l.toFixed(2)).join('  ') }}</dd>
                <dt class="text-muted">Processor</dt><dd class="truncate" :title="s.cpu.brand">{{ s.cpu.brand }}</dd>
                <dt class="text-muted">Kernel</dt><dd class="truncate font-mono text-[13px]">{{ s.kernel }}</dd>
                <template v-if="info?.docker"><dt class="text-muted">Docker</dt><dd class="num">{{ info.docker.version }}</dd></template>
              </dl>

              <h2 class="mt-8 text-sm font-medium">Cores</h2>
              <div class="mt-3 flex h-10 items-end gap-1" role="img" :aria-label="`Per-core load: ${s.cpu.per_core.map((c) => c.toFixed(0) + '%').join(', ')}`">
                <UTooltip v-for="(c, i) in s.cpu.per_core" :key="i" :text="`Core ${i}: ${c.toFixed(0)}%`">
                  <div class="flex h-full flex-1 items-end rounded-sm bg-accented/40">
                    <div class="w-full rounded-sm bg-primary transition-[height] duration-700" :style="{ height: `${Math.max(4, c)}%` }" />
                  </div>
                </UTooltip>
              </div>

              <template v-if="temps.length">
                <h2 class="mt-8 text-sm font-medium">Temperatures</h2>
                <ul class="mt-3 space-y-1.5 text-sm">
                  <li v-for="t in temps" :key="t.label" class="flex justify-between gap-2">
                    <span class="truncate text-muted">{{ t.label }}</span>
                    <span class="num" :class="t.celsius >= 80 ? 'text-error' : t.celsius >= 65 ? 'text-warning' : ''">{{ t.celsius.toFixed(0) }} °C</span>
                  </li>
                </ul>
              </template>
            </section>
          </div>
        </template>
        <div v-else-if="sys.loading.value" class="grid gap-4 lg:grid-cols-3">
          <USkeleton v-for="i in 3" :key="i" class="h-44 rounded-xl" />
        </div>
      </div>

      <UModal :open="!!powerAction" :title="powerAction === 'reboot' ? `Reboot ${entry?.name ?? 'this machine'}?` : `Shut down ${entry?.name ?? 'this machine'}?`" @update:open="(o) => { if (!o) powerAction = null }">
        <template #body>
          <p class="text-sm text-muted">
            Running containers stop{{ powerAction === 'reboot' ? ' and start again with their restart policy' : '' }}.
            <template v-if="powerAction === 'shutdown'"> You'll need physical access to turn it back on.</template>
            <template v-if="entry?.local"> This machine is the hub, so this panel goes offline too.</template>
          </p>
        </template>
        <template #footer>
          <div class="flex w-full justify-end gap-2">
            <UButton color="neutral" variant="ghost" label="Cancel" @click="powerAction = null" />
            <UButton color="error" :loading="powerBusy" :label="powerAction === 'reboot' ? 'Reboot now' : 'Shut down now'" @click="runPower" />
          </div>
        </template>
      </UModal>
    </template>
  </UDashboardPanel>
</template>
