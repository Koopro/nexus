<script setup lang="ts">
import type { HistoryPoint, Snapshot } from '~/composables/types'

const route = useRoute()
const node = computed(() => String(route.params.node))
const { nodes } = useNodes()
const entry = computed(() => nodes.value.find((n) => n.id === node.value))
const { info } = useNodeInfo(node)
const toast = useToast()
const { t } = useI18n()

const sys = usePolling(async () => {
  const snap = await api<Snapshot>(nodePath(node.value, 'system'))
  if (entry.value) shareSnapshot(entry.value, snap)
  return snap
}, 2000)

// Live, or the averages the machine writes down every five minutes.
const RANGES = { live: 0, day: 86_400, week: 7 * 86_400, month: 30 * 86_400 } as const
type PastPoint = HistoryPoint & { cpu_max: number; mem_max: number; rx_max: number; tx_max: number }
const range = ref<keyof typeof RANGES>('live')
const rangeItems = computed(() => (Object.keys(RANGES) as (keyof typeof RANGES)[]).map((value) => ({ value, label: t(`node.history.${value}`) })))
const past = ref<{ range: string; step: number; points: PastPoint[] } | null>(null)
async function loadPast() {
  const want = range.value
  if (want === 'live') return
  try {
    const r = await api<{ step: number; points: PastPoint[] }>(nodePath(node.value, `system/history?range=${want}`))
    // Older agents don't know ranges and answer with the plain live list.
    if (range.value === want) past.value = Array.isArray(r) ? { range: want, step: 300, points: [] } : { range: want, ...r }
  } catch (e) {
    toast.add({ title: t('common.requestFailed'), description: apiError(e), color: 'error' })
  }
}
watch(range, loadPast)
usePolling(loadPast, 5 * 60 * 1000)
const chart = computed(() => {
  if (range.value === 'live') return { points: h.value, more: {} }
  const p = past.value?.range === range.value ? past.value : null
  return { points: p?.points ?? [], more: { span: RANGES[range.value], step: p?.step, empty: p ? t('node.history.empty') : t('common.loading') } }
})
function line(key: 'cpu' | 'mem' | 'rx' | 'tx', label: string, color = 'var(--ui-primary)') {
  const points = chart.value.points
  return { label, color, values: points.map((p) => p[key]), peaks: range.value === 'live' ? undefined : (points as PastPoint[]).map((p) => p[`${key}_max`]) }
}

// The full 10-minute history once, then only the points added since the last one we have.
let histNode = ''
const hist = usePolling(async (): Promise<HistoryPoint[]> => {
  if (range.value !== 'live' && hist.data.value) return hist.data.value
  const have: HistoryPoint[] = histNode === node.value ? (hist.data.value ?? []) : []
  const since = have.at(-1)?.t ?? 0
  const fresh = await api<HistoryPoint[]>(nodePath(node.value, `system/history${since ? `?since=${since}` : ''}`))
  histNode = node.value
  return fresh.length ? [...have, ...fresh].slice(-300) : have
}, 4000)

// A machine that does not answer may be asleep or off: offer Wake-on-LAN.
const waking = ref(false)
const { wake } = useWake()
async function wakeNode() {
  waking.value = true
  await wakeWithToast(entry.value?.name ?? node.value, () => wake({ node: node.value }))
  waking.value = false
}

const s = computed(() => sys.data.value)
const retrying = ref(false)
async function retry() {
  retrying.value = true
  await Promise.all([sys.refresh(), hist.refresh()])
  retrying.value = false
}
const h = computed(() => hist.data.value ?? [])
const times = computed(() => chart.value.points.map((p) => p.t))
const memPct = computed(() => (s.value ? percentOf(s.value.memory.used, s.value.memory.total) : 0))
const rx = computed(() => s.value?.networks.reduce((a, n) => a + n.rx_rate, 0) ?? 0)
const tx = computed(() => s.value?.networks.reduce((a, n) => a + n.tx_rate, 0) ?? 0)
// Interfaces that never moved a byte (ifb, dummy, unused NICs) are noise.
const nets = computed(() => (s.value?.networks ?? []).filter((n) => n.rx_total + n.tx_total > 0 && n.interface !== 'lo'))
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
      title: t(powerAction.value === 'reboot' ? 'node.power.rebooting' : 'node.power.shuttingDown', { name: entry.value?.name ?? node.value }),
      description: powerAction.value === 'reboot' ? t('node.power.backSoon') : undefined,
      color: 'warning',
      icon: 'i-lucide-power',
    })
  } catch (e) {
    toast.add({ title: t('node.power.failed'), description: apiError(e), color: 'error' })
  } finally {
    powerBusy.value = false
    powerAction.value = null
  }
}
const powerItems = computed(() => [
  [
    { label: t('node.power.rebootMenu'), icon: 'i-lucide-rotate-ccw', onSelect: (): void => { powerAction.value = 'reboot' } },
    { label: t('node.power.shutdownMenu'), icon: 'i-lucide-power', color: 'error' as const, onSelect: (): void => { powerAction.value = 'shutdown' } },
  ],
])
</script>

<template>
  <UDashboardPanel :id="`node-${node}`">
    <template #header>
      <NodeShell :node="node">
        <template #right>
          <SupportSummary :node="node" />
          <UDropdownMenu v-if="info?.features.power" :items="powerItems" :content="{ align: 'end' }">
            <UButton icon="i-lucide-power" :label="t('node.power.label')" color="neutral" variant="ghost" />
          </UDropdownMenu>
        </template>
      </NodeShell>
    </template>

    <template #body>
      <div class="mx-auto w-full max-w-7xl space-y-4">
        <UAlert
          v-if="sys.error.value && s"
          color="warning"
          variant="subtle"
          icon="i-lucide-wifi-off"
          :title="t('node.lostContact')"
          :description="sys.error.value"
        />
        <div v-else-if="sys.error.value" class="mx-auto max-w-md py-16 text-center">
          <div class="mx-auto flex size-12 items-center justify-center rounded-full bg-error/10">
            <UIcon name="i-lucide-wifi-off" class="size-6 text-error" />
          </div>
          <h2 class="mt-4 text-lg font-semibold">{{ t('node.cantReach', { name: entry?.name ?? t('node.thisMachine') }) }}</h2>
          <p class="mt-1 text-sm text-muted">{{ t('node.noAnswer', { url: entry?.url ?? '' }) }}</p>
          <p class="mt-3 font-mono text-xs text-dimmed">{{ sys.error.value }}</p>
          <div class="mt-6 flex justify-center gap-2">
            <UButton v-if="!entry?.local" icon="i-lucide-sunrise" :label="t('wake.wakeMachine')" :loading="waking" @click="wakeNode" />
            <UButton icon="i-lucide-refresh-cw" :color="entry?.local ? 'primary' : 'neutral'" :variant="entry?.local ? 'solid' : 'outline'" :label="t('common.retry')" :loading="retrying" @click="retry" />
            <UButton to="/settings" color="neutral" variant="ghost" :label="t('node.checkAddress')" />
          </div>
          <p class="mt-4 text-xs text-dimmed">{{ t('node.keepsTrying') }}</p>
        </div>

        <template v-if="s">
          <UTabs v-model="range" :items="rangeItems" :content="false" size="xs" color="neutral" class="w-full sm:w-auto sm:max-w-md" :aria-label="t('node.history.label')" />
          <div class="grid gap-4 lg:grid-cols-3">
            <MetricTile label="CPU" :value="formatPercent(s.cpu.usage)" :sub="t('node.coresLoad', { n: s.cpu.cores, load: formatNumber(s.load[0], 2) })" :tone="usageColor(s.cpu.usage)">
              <TimeChart :times="times" :series="[line('cpu', 'CPU')]" v-bind="chart.more" :max="100" :height="72" :format="(v) => formatPercent(v)" />
            </MetricTile>
            <MetricTile :label="t('node.memory')" :value="formatPercent(memPct)" :sub="t('node.usedOf', { used: formatBytes(s.memory.used), total: formatBytes(s.memory.total) })" :tone="usageColor(memPct)">
              <TimeChart :times="times" :series="[line('mem', t('node.memory'))]" v-bind="chart.more" :max="100" :height="72" :format="(v) => formatPercent(v)" />
            </MetricTile>
            <MetricTile :label="t('node.network')" :value="formatRate(rx + tx)" :sub="`↓ ${formatRate(rx)}   ↑ ${formatRate(tx)}`">
              <TimeChart
                :times="times"
                :series="[line('rx', t('node.download')), line('tx', t('node.upload'), 'var(--ui-info)')]"
                v-bind="chart.more"
                :height="72"
                :format="formatRate"
              />
            </MetricTile>
          </div>

          <div class="grid gap-4 lg:grid-cols-5">
            <section class="rounded-xl border border-default bg-default p-5 lg:col-span-3">
              <h2 class="text-xs font-medium tracking-wide text-muted uppercase">{{ t('node.storage') }}</h2>
              <div class="mt-4 space-y-4">
                <Meter
                  v-for="d in disks"
                  :key="d.name + d.mount"
                  size="lg"
                  :label="d.mount === '/' || d.mount === '/host' ? t('node.rootMount') : d.mount"
                  :value="percentOf(d.total - d.available, d.total)"
                  :detail="t('node.freeOf', { free: formatBytes(d.available), total: formatBytes(d.total), fs: d.fs })"
                />
                <p v-if="!disks.length" class="text-sm text-muted">{{ t('node.noDisks') }}</p>
              </div>

              <h2 class="mt-8 text-xs font-medium tracking-wide text-muted uppercase">{{ t('node.interfaces') }}</h2>
              <table class="mt-2 w-full text-sm">
                <tbody class="num">
                  <tr v-for="n in nets" :key="n.interface" class="border-t border-default first:border-0">
                    <td class="py-2 font-mono text-[13px]">{{ n.interface }}</td>
                    <td class="py-2 text-right">↓ {{ formatRate(n.rx_rate) }}</td>
                    <td class="py-2 text-right">↑ {{ formatRate(n.tx_rate) }}</td>
                    <td class="hidden py-2 text-right text-dimmed sm:table-cell">{{ t('node.totals', { rx: formatBytes(n.rx_total), tx: formatBytes(n.tx_total) }) }}</td>
                  </tr>
                </tbody>
              </table>
            </section>

            <section class="rounded-xl border border-default bg-default p-5 lg:col-span-2">
              <h2 class="text-xs font-medium tracking-wide text-muted uppercase">{{ t('node.system') }}</h2>
              <dl class="mt-4 grid grid-cols-[7rem_1fr] gap-x-4 gap-y-2.5 text-sm">
                <dt class="text-muted">{{ t('node.host') }}</dt><dd class="truncate font-mono text-[13px]">{{ s.hostname }}</dd>
                <dt class="text-muted">{{ t('node.uptime') }}</dt><dd class="num">{{ formatUptime(s.uptime_secs) }}</dd>
                <dt class="text-muted">{{ t('node.load') }}</dt><dd class="num">{{ s.load.map((l) => formatNumber(l, 2)).join('  ') }}</dd>
                <dt class="text-muted">{{ t('node.processor') }}</dt><dd class="truncate" :title="s.cpu.brand">{{ s.cpu.brand }}</dd>
                <dt class="text-muted">Kernel</dt><dd class="truncate font-mono text-[13px]">{{ s.kernel }}</dd>
                <template v-if="info?.docker"><dt class="text-muted">Docker</dt><dd class="num">{{ info.docker.version }}</dd></template>
              </dl>

              <h2 class="mt-8 text-xs font-medium tracking-wide text-muted uppercase">{{ t('node.cores') }} <span class="num normal-case tracking-normal text-dimmed">· {{ s.cpu.per_core.length }}</span></h2>
              <div class="mt-3 flex h-10 items-end gap-1" role="img" :aria-label="t('node.perCoreAria', { list: s.cpu.per_core.map((c) => formatPercent(c)).join(', ') })">
                <UTooltip v-for="(c, i) in s.cpu.per_core" :key="i" :text="t('node.coreTip', { i, pct: formatPercent(c) })">
                  <div class="flex h-full flex-1 items-end rounded-sm bg-accented/40">
                    <div class="w-full rounded-sm bg-primary transition-[height] duration-700" :style="{ height: `${Math.max(4, c)}%` }" />
                  </div>
                </UTooltip>
              </div>

              <template v-if="temps.length">
                <h2 class="mt-8 text-xs font-medium tracking-wide text-muted uppercase">{{ t('node.temperatures') }}</h2>
                <ul class="mt-3 space-y-1.5 text-sm">
                  <li v-for="t in temps" :key="t.label" class="flex justify-between gap-2">
                    <span class="truncate text-muted">{{ t.label }}</span>
                    <span class="num" :class="t.celsius >= 80 ? 'text-error' : t.celsius >= 65 ? 'text-warning' : ''">{{ formatNumber(t.celsius) }} °C</span>
                  </li>
                </ul>
              </template>
            </section>
          </div>
        </template>
        <div v-else-if="sys.loading.value && !sys.error.value" class="grid gap-4 lg:grid-cols-3">
          <USkeleton v-for="i in 3" :key="i" class="h-44 rounded-xl" />
        </div>
      </div>

      <UModal :open="!!powerAction" :title="t(powerAction === 'reboot' ? 'node.power.confirmReboot' : 'node.power.confirmShutdown', { name: entry?.name ?? t('node.thisMachine') })" @update:open="(o) => { if (!o) powerAction = null }">
        <template #body>
          <p class="text-sm text-muted">
            {{ powerAction === 'reboot' ? t('node.power.rebootNote') : t('node.power.shutdownNote') }}
            <template v-if="powerAction === 'shutdown'"> {{ t('node.power.physicalAccess') }}</template>
            <template v-if="entry?.local"> {{ t('node.power.hubNote') }}</template>
          </p>
        </template>
        <template #footer>
          <div class="flex w-full justify-end gap-2">
            <UButton color="neutral" variant="ghost" :label="t('common.cancel')" @click="powerAction = null" />
            <UButton color="error" :loading="powerBusy" :label="powerAction === 'reboot' ? t('node.power.rebootNow') : t('node.power.shutdownNow')" @click="runPower" />
          </div>
        </template>
      </UModal>
    </template>
  </UDashboardPanel>
</template>
