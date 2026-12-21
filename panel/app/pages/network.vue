<script setup lang="ts">
import type { NetDevice, NetworkMap } from '~/composables/network'
import { INFRA_KINDS, PORT_NAMES, kindLabel, deviceName, ipKey, isNew, webUrl } from '~/composables/network'
import { NET_ICON_NAMES } from '~/utils/netIcons'

const route = useRoute()
const router = useRouter()
const { nodes } = useNodes()
const toast = useToast()
const { t } = useI18n()

// Each machine maps the network it sits on; the hub's own LAN is the default.
const node = computed(() => String(route.query.node ?? 'local'))
const nodeItems = computed(() => nodes.value.map((n) => ({ label: n.name, value: n.id })))
function pickNode(id: string) {
  selected.value = null
  router.replace({ query: { ...route.query, node: id === 'local' ? undefined : id } })
}

const poll = usePolling(() => api<NetworkMap>(nodePath(node.value, 'network')), 4000)
watch(node, () => {
  poll.loading.value = true
  poll.data.value = null
  poll.refresh()
})
const map = computed(() => poll.data.value)
const devices = computed(() => map.value?.devices ?? [])
const scanning = computed(() => !!map.value?.scanning || starting.value)

const selected = ref<string | null>(null)
const sel = computed(() => devices.value.find((d) => d.id === selected.value) ?? null)
const canvasRef = useTemplateRef('canvasRef')

const starting = ref(false)
async function scan() {
  starting.value = true
  try {
    await api(nodePath(node.value, 'network/scan'), { method: 'POST' })
    await poll.refresh()
  } catch (e) {
    toast.add({ title: t('network.scanFailed'), description: apiError(e), color: 'error' })
  } finally {
    starting.value = false
  }
}

const online = computed(() => devices.value.filter((d) => d.online))
const offline = computed(() => devices.value.filter((d) => !d.online))
const fresh = computed(() => (map.value ? devices.value.filter((d) => d.online && isNew(d, map.value!)) : []))
const managedSwitches = computed(() => devices.value.filter((d) => d.snmp && (d.kind === 'switch' || d.kind === 'router')))

// Ticks once a second so "scanned 12s ago" stays true without refetching.
const now = ref(Date.now())
let clock: ReturnType<typeof setInterval> | undefined
onMounted(() => (clock = setInterval(() => (now.value = Date.now()), 1000)))
onBeforeUnmount(() => clearInterval(clock))

const subtitle = computed(() => {
  const m = map.value
  if (!m) return ''
  const nets = m.subnets.map((s) => s.cidr).join(', ')
  if (scanning.value) return `${nets ? `${nets} · ` : ''}${t('network.scanningLower')}`
  if (!m.last_scan) return nets
  const when = relativeTime(m.last_scan * 1000, now.value)
  return `${nets ? `${nets} · ` : ''}${m.duration_ms ? t('network.scannedTook', { when, secs: formatNumber(m.duration_ms / 1000, 1) }) : t('network.scanned', { when })}`
})

// ------------------------------------------------------------------------------------------
// List

const q = ref('')
const filter = ref<'all' | 'online' | 'offline' | 'new'>('all')
const filterItems = computed(() => [
  { label: t('network.filter.all', { n: devices.value.length }), value: 'all' },
  { label: t('network.filter.online', { n: online.value.length }), value: 'online' },
  { label: t('network.filter.offline', { n: offline.value.length }), value: 'offline' },
  ...(fresh.value.length ? [{ label: t('network.filter.new', { n: fresh.value.length }), value: 'new' }] : []),
])
const rows = computed(() => {
  const term = q.value.trim().toLowerCase()
  const freshIds = new Set(fresh.value.map((d) => d.id))
  return devices.value
    .filter((d) => {
      if (filter.value === 'online' && !d.online) return false
      if (filter.value === 'offline' && d.online) return false
      if (filter.value === 'new' && !freshIds.has(d.id)) return false
      if (!term) return true
      return [deviceName(d), d.ip, d.mac ?? '', d.vendor ?? '', d.hostname ?? '', kindLabel(d.kind), d.model ?? '']
        .some((v) => v.toLowerCase().includes(term))
    })
    .sort((a, b) => {
      const infra = (d: NetDevice) => (d.is_gateway ? 0 : INFRA_KINDS.includes(d.kind) ? 1 : 2)
      return infra(a) - infra(b) || Number(b.online) - Number(a.online) || ipKey(a.ip) - ipKey(b.ip)
    })
})
const search = useTemplateRef('search')
defineShortcuts({
  '/': () => search.value?.inputRef?.focus(),
  escape: () => (selected.value = null),
})

function pick(d: NetDevice) {
  selected.value = d.id
  canvasRef.value?.focus(d.id)
}

// ------------------------------------------------------------------------------------------
// Details

const parentOf = computed(() => {
  if (!sel.value || !map.value) return null
  const l = map.value.links.find((x) => x.to === sel.value!.id)
  if (!l) return null
  const p = devices.value.find((d) => d.id === l.from)
  return p ? { device: p, link: l } : null
})
const childCount = computed(() => (sel.value ? (map.value?.links.filter((l) => l.from === sel.value!.id).length ?? 0) : 0))

/** A Nexus agent this hub does not control yet. */
const addable = computed(() => {
  const d = sel.value
  if (!d || !d.nexus || d.is_self) return false
  return !nodes.value.some((n) => n.url && n.url.includes(`//${d.ip}:`))
})
const knownNode = computed(() => {
  const d = sel.value
  if (!d) return null
  if (d.is_self && node.value === 'local') return nodes.value.find((n) => n.local) ?? null
  return nodes.value.find((n) => n.url && n.url.includes(`//${d.ip}:`)) ?? null
})

function since(secs: number) {
  return relativeTime(secs * 1000, now.value)
}
function firstSeen(secs: number) {
  return new Date(secs * 1000).toLocaleDateString(intlLocale(), { day: 'numeric', month: 'short', year: 'numeric' })
}
// Wake-on-LAN, sent from the machine whose map this is (it sits in the device's network).
const wakeApi = useWake()
onMounted(() => wakeApi.load().catch(() => {}))
const canWake = computed(() => !!sel.value?.mac && !sel.value.is_self && !sel.value.randomized_mac)
const wakeSaved = computed(() => wakeApi.data.value?.targets.find((x) => x.mac === sel.value?.mac) ?? null)
const waking = ref(false)
async function wakeSel() {
  const d = sel.value
  if (!d?.mac) return
  waking.value = true
  await wakeWithToast(deviceName(d), () => wakeApi.wake({ mac: d.mac!, ip: d.ip, via: node.value }))
  waking.value = false
}

const copied = ref<string | null>(null)
async function copy(v: string) {
  if (!(await copyText(v))) return
  copied.value = v
  setTimeout(() => (copied.value = null), 1200)
}
</script>

<template>
  <UDashboardPanel id="network">
    <template #header>
      <UDashboardNavbar :title="t('nav.network')">
        <template #leading><UDashboardSidebarCollapse /></template>
        <template #right>
          <USelect
            v-if="nodes.length > 1"
            :model-value="node"
            :items="nodeItems"
            size="sm"
            class="w-44"
            icon="i-lucide-server"
            :aria-label="t('network.mapOf')"
            @update:model-value="pickNode(String($event))"
          />
          <UButton
            icon="i-lucide-radar"
            :label="scanning ? t('network.scanning') : t('network.scanNow')"
            :loading="scanning"
            :disabled="map?.enabled === false"
            size="sm"
            @click="scan"
          />
        </template>
      </UDashboardNavbar>
    </template>

    <template #body>
      <div class="mx-auto w-full max-w-7xl space-y-6 py-2">
        <section>
          <h2 class="text-2xl font-semibold tracking-tight">
            <template v-if="!map">{{ t('network.loadingMap') }}</template>
            <template v-else-if="!devices.length && scanning">{{ t('network.looking') }}</template>
            <template v-else>
              {{ t('network.online', online.length) }}
            </template>
          </h2>
          <p class="mt-1 text-sm text-muted">
            <span class="num">{{ subtitle }}</span>
            <template v-if="offline.length"> · {{ t('network.offlineCount', { n: offline.length }) }}</template>
          </p>

          <UAlert v-if="poll.error.value && !map" class="mt-4" color="error" variant="subtle" icon="i-lucide-circle-alert" :title="t('network.loadFailed')" :description="poll.error.value" />
          <UAlert
            v-else-if="map && !map.enabled"
            class="mt-4"
            color="neutral"
            variant="subtle"
            icon="i-lucide-radar"
            :title="t('network.off')"
            :description="t('network.offHow')"
          />
          <UAlert v-else-if="map?.error" class="mt-4" color="warning" variant="subtle" icon="i-lucide-triangle-alert" :title="map.error" />
          <UAlert
            v-if="fresh.length"
            class="mt-4"
            color="warning"
            variant="subtle"
            icon="i-lucide-sparkles"
            :title="t('network.newJoined', fresh.length)"
            :description="fresh.slice(0, 4).map((d) => (deviceName(d) === d.ip ? d.ip : `${deviceName(d)} (${d.ip})`)).join(', ') + (fresh.length > 4 ? ', …' : '')"
            :actions="[{ label: t('network.show'), color: 'neutral', variant: 'outline', onClick: () => (filter = 'new') }]"
          />
        </section>

        <section class="grid gap-4 lg:grid-cols-[1fr_20rem]">
          <div class="relative h-[62vh] min-h-[420px] overflow-hidden rounded-xl border border-default bg-elevated/30">
            <NetworkCanvas
              v-if="devices.length"
              ref="canvasRef"
              :devices="devices"
              :links="map?.links ?? []"
              :gateway="map?.gateway ?? null"
              :selected="selected"
              :storage-key="node"
              @select="selected = $event"
            />
            <div v-else class="flex h-full flex-col items-center justify-center gap-2 p-6 text-center text-sm text-muted">
              <UIcon :name="scanning ? 'i-lucide-loader-circle' : 'i-lucide-radar'" class="size-6" :class="scanning ? 'animate-spin' : ''" />
              <p v-if="scanning">{{ t('network.scanningLong') }}</p>
              <p v-else-if="map">{{ t('network.noDevices') }}</p>
            </div>

            <div v-if="devices.length" class="pointer-events-none absolute inset-x-3 bottom-3 flex items-end justify-between gap-3">
              <div class="pointer-events-auto flex flex-wrap items-center gap-x-4 gap-y-1 rounded-lg bg-default/85 px-3 py-2 text-xs text-muted ring ring-default backdrop-blur">
                <span class="flex items-center gap-1.5"><span class="h-px w-5 bg-zinc-400" />{{ t('network.legend.switch') }}</span>
                <span class="flex items-center gap-1.5"><span class="w-5 border-t border-dashed border-zinc-400" />{{ t('network.legend.guess') }}</span>
                <span class="flex items-center gap-1.5"><span class="size-2 rounded-full bg-emerald-500" />{{ t('network.legend.nexus') }}</span>
                <span class="flex items-center gap-1.5"><span class="size-2 rounded-full bg-red-500" />{{ t('network.legend.offline') }}</span>
              </div>
              <div class="pointer-events-auto flex gap-1 rounded-lg bg-default/85 p-1 ring ring-default backdrop-blur">
                <UTooltip :text="t('network.fit')">
                  <UButton icon="i-lucide-scan" size="xs" color="neutral" variant="ghost" :aria-label="t('network.fit')" @click="canvasRef?.fit()" />
                </UTooltip>
                <UTooltip :text="t('network.resetTip')">
                  <UButton icon="i-lucide-rotate-ccw" size="xs" color="neutral" variant="ghost" :aria-label="t('network.resetAria')" @click="canvasRef?.resetLayout()" />
                </UTooltip>
              </div>
            </div>
          </div>

          <aside class="rounded-xl border border-default p-5 lg:h-[62vh] lg:min-h-[420px] lg:overflow-y-auto">
            <template v-if="sel">
              <div class="flex items-start gap-3">
                <span class="flex size-10 shrink-0 items-center justify-center rounded-lg bg-elevated">
                  <UIcon :name="NET_ICON_NAMES[sel.kind] ?? NET_ICON_NAMES.unknown!" class="size-5" />
                </span>
                <div class="min-w-0 flex-1">
                  <h2 class="truncate font-semibold">{{ deviceName(sel) }}</h2>
                  <p class="text-sm text-muted">
                    {{ sel.is_self ? t('network.thisMachine') : sel.is_gateway ? t('network.gateway') : kindLabel(sel.kind) }}
                    <template v-if="sel.model"> · {{ sel.model }}</template>
                  </p>
                </div>
                <UButton icon="i-lucide-x" size="xs" color="neutral" variant="ghost" :aria-label="t('network.closeDetails')" @click="selected = null" />
              </div>

              <div class="mt-3 flex items-center gap-2 text-sm">
                <StatusDot :status="sel.online ? 'ok' : 'error'" />
                <span v-if="sel.online">{{ t('common.online') }}<template v-if="sel.rtt_ms != null && !sel.is_self"> · <span class="num">{{ sel.rtt_ms < 1 ? '<1' : Math.round(sel.rtt_ms) }} ms</span></template></span>
                <span v-else class="text-error">{{ t('network.offlineSince', { when: since(sel.last_seen) }) }}</span>
              </div>

              <div class="mt-4 flex flex-wrap gap-2">
                <UButton v-if="webUrl(sel)" :to="webUrl(sel)!" target="_blank" icon="i-lucide-external-link" :label="t('network.openWeb')" size="sm" color="neutral" variant="outline" />
                <UButton v-if="knownNode" :to="`/nodes/${knownNode.id}`" icon="i-lucide-gauge" :label="t('network.openDashboard')" size="sm" color="neutral" variant="outline" />
                <UButton
                  v-else-if="addable"
                  :to="{ path: '/settings', query: { add: '1', url: sel.ip, name: deviceName(sel) } }"
                  icon="i-lucide-plus"
                  :label="t('network.addAsMachine')"
                  size="sm"
                />
                <template v-if="canWake">
                  <UButton
                    icon="i-lucide-sunrise"
                    :label="t('wake.wake')"
                    size="sm"
                    :color="sel.online ? 'neutral' : 'primary'"
                    :variant="sel.online ? 'outline' : 'solid'"
                    :loading="waking"
                    @click="wakeSel"
                  />
                  <UButton
                    v-if="wakeSaved"
                    to="/wake"
                    icon="i-lucide-calendar-clock"
                    :label="t('wake.inList')"
                    size="sm"
                    color="neutral"
                    variant="ghost"
                  />
                  <UButton
                    v-else
                    :to="{ path: '/wake', query: { add: '1', mac: sel.mac, ip: sel.ip, name: deviceName(sel), via: node } }"
                    icon="i-lucide-calendar-plus"
                    :label="t('wake.saveFromMap')"
                    size="sm"
                    color="neutral"
                    variant="ghost"
                  />
                </template>
              </div>

              <dl class="mt-5 space-y-3 text-sm">
                <div>
                  <dt class="text-xs text-muted">{{ t('network.ip') }}</dt>
                  <dd class="flex items-center gap-1 font-mono">
                    {{ sel.ip }}
                    <UButton size="xs" color="neutral" variant="link" :icon="copied === sel.ip ? 'i-lucide-check' : 'i-lucide-copy'" :aria-label="t('network.copyIp')" @click="copy(sel.ip)" />
                  </dd>
                </div>
                <div v-if="sel.hostname">
                  <dt class="text-xs text-muted">{{ t('network.hostname') }}</dt>
                  <dd class="break-all font-mono">{{ sel.hostname }}</dd>
                </div>
                <div v-if="sel.mac">
                  <dt class="text-xs text-muted">{{ t('network.mac') }}</dt>
                  <dd class="font-mono">
                    {{ sel.mac }}
                    <span v-if="sel.vendor" class="font-sans text-muted"> · {{ sel.vendor }}</span>
                    <span v-else-if="sel.randomized_mac" class="font-sans text-muted"> · {{ t('network.privateLower') }}</span>
                  </dd>
                </div>
                <div v-if="parentOf">
                  <dt class="text-xs text-muted">{{ t('network.connectedTo') }}</dt>
                  <dd>
                    <button class="text-left underline decoration-dotted underline-offset-2 hover:text-highlighted" @click="pick(parentOf.device)">
                      {{ deviceName(parentOf.device) }}
                    </button>
                    <span v-if="parentOf.link.port" class="text-muted"> · {{ parentOf.link.port }}</span>
                    <span v-if="parentOf.link.via === 'assumed'" class="block text-xs text-muted">{{ t('network.guessNote') }}</span>
                  </dd>
                </div>
                <div v-if="childCount">
                  <dt class="text-xs text-muted">{{ t('network.behind') }}</dt>
                  <dd class="num">{{ childCount }}</dd>
                </div>
                <div v-if="sel.ports.length">
                  <dt class="mb-1 text-xs text-muted">{{ t('network.ports') }}</dt>
                  <dd class="flex flex-wrap gap-1">
                    <UBadge v-for="p in sel.ports" :key="p" color="neutral" variant="subtle" size="sm" class="font-mono">
                      {{ p }}<span v-if="PORT_NAMES[p]" class="font-sans text-muted">&nbsp;{{ PORT_NAMES[p] }}</span>
                    </UBadge>
                  </dd>
                </div>
                <div v-if="sel.services.length">
                  <dt class="mb-1 text-xs text-muted">{{ t('network.announces') }}</dt>
                  <dd class="flex flex-wrap gap-1">
                    <UBadge v-for="s in sel.services" :key="s" color="neutral" variant="outline" size="sm">{{ s }}</UBadge>
                  </dd>
                </div>
                <div v-if="sel.description">
                  <dt class="text-xs text-muted">{{ t('network.reports') }}</dt>
                  <dd class="line-clamp-3 text-muted" :title="sel.description">{{ sel.description }}</dd>
                </div>
                <div>
                  <dt class="text-xs text-muted">{{ t('network.firstSeen') }}</dt>
                  <dd>{{ firstSeen(sel.first_seen) }}</dd>
                </div>
              </dl>
            </template>

            <template v-else>
              <h2 class="font-semibold">{{ t('network.yours') }}</h2>
              <p class="mt-1 text-sm text-muted">{{ t('network.hint') }}</p>
              <ul class="mt-5 space-y-2 text-sm">
                <li v-for="k in (['router', 'switch', 'access_point', 'server', 'nas', 'computer', 'media', 'iot', 'phone', 'printer', 'camera', 'virtual', 'unknown'] as const)" v-show="online.some((d) => d.kind === k)" :key="k" class="flex items-center gap-2">
                  <UIcon :name="NET_ICON_NAMES[k]!" class="size-4 text-muted" />
                  <span class="flex-1">{{ kindLabel(k) }}</span>
                  <span class="num text-muted">{{ online.filter((d) => d.kind === k).length }}</span>
                </li>
              </ul>
              <p v-if="devices.length && !managedSwitches.length" class="mt-6 rounded-lg bg-elevated/60 p-3 text-xs text-muted">
                {{ t('network.noSnmp') }}
              </p>
            </template>
          </aside>
        </section>

        <section>
          <div class="mb-3 flex flex-wrap items-center gap-2">
            <h2 class="mr-auto text-sm font-medium text-muted">{{ t('network.devices') }}</h2>
            <UTabs v-model="filter" :items="filterItems" :content="false" size="xs" color="neutral" variant="pill" />
            <UInput ref="search" v-model="q" icon="i-lucide-search" :placeholder="t('network.searchPh')" :aria-label="t('network.searchPh')" size="sm" class="w-56">
              <template #trailing><UKbd value="/" /></template>
            </UInput>
          </div>
          <div class="overflow-hidden rounded-xl border border-default">
            <table class="w-full text-sm">
              <thead class="bg-elevated/50 text-left text-xs text-muted">
                <tr>
                  <th class="px-4 py-2 font-medium">{{ t('network.col.device') }}</th>
                  <th class="px-4 py-2 font-medium">{{ t('network.ip') }}</th>
                  <th class="hidden px-4 py-2 font-medium md:table-cell">{{ t('network.col.vendor') }}</th>
                  <th class="hidden px-4 py-2 font-medium lg:table-cell">{{ t('network.mac') }}</th>
                  <th class="px-4 py-2 text-right font-medium">{{ t('network.col.seen') }}</th>
                </tr>
              </thead>
              <tbody class="divide-y divide-default">
                <tr
                  v-for="d in rows"
                  :key="d.id"
                  class="cursor-pointer transition-colors hover:bg-elevated/50"
                  :class="[d.id === selected ? 'bg-elevated/70' : '', d.online ? '' : 'text-muted']"
                  tabindex="0"
                  @click="pick(d)"
                  @keydown.enter="pick(d)"
                >
                  <td class="px-4 py-2.5">
                    <div class="flex items-center gap-2.5">
                      <UIcon :name="NET_ICON_NAMES[d.kind] ?? NET_ICON_NAMES.unknown!" class="size-4 shrink-0 text-muted" />
                      <span class="truncate font-medium" :class="d.online ? 'text-highlighted' : ''">{{ deviceName(d) }}</span>
                      <UBadge v-if="d.is_self" :label="t('network.thisMachine')" size="sm" color="primary" variant="subtle" />
                      <UBadge v-else-if="map && isNew(d, map)" :label="t('network.new')" size="sm" color="warning" variant="subtle" />
                      <UBadge v-if="d.nexus && !d.is_self" label="Nexus" size="sm" color="primary" variant="outline" />
                    </div>
                  </td>
                  <td class="px-4 py-2.5 font-mono text-xs">{{ d.ip }}</td>
                  <td class="hidden px-4 py-2.5 text-muted md:table-cell">{{ d.vendor ?? (d.randomized_mac ? t('network.private') : '–') }}</td>
                  <td class="hidden px-4 py-2.5 font-mono text-xs text-muted lg:table-cell">{{ d.mac ?? '–' }}</td>
                  <td class="num px-4 py-2.5 text-right text-xs">
                    <span v-if="d.online" class="inline-flex items-center gap-1.5 text-muted"><StatusDot status="ok" />{{ t('network.now') }}</span>
                    <span v-else class="inline-flex items-center gap-1.5"><StatusDot status="error" />{{ since(d.last_seen) }}</span>
                  </td>
                </tr>
                <tr v-if="!rows.length">
                  <td colspan="5" class="px-4 py-8 text-center text-sm text-muted">
                    {{ devices.length ? t('network.noMatch') : t('network.nothing') }}
                  </td>
                </tr>
              </tbody>
            </table>
          </div>
        </section>
      </div>
    </template>
  </UDashboardPanel>
</template>
