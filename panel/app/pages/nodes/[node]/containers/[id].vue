<script setup lang="ts">
import type { ContainerStats } from '~/composables/types'

const route = useRoute()
const router = useRouter()
const node = computed(() => String(route.params.node))
const id = computed(() => String(route.params.id))
const { info: nodeInfo } = useNodeInfo(node)
const toast = useToast()

// Docker inspect output; only the fields shown below are read.
interface Inspect {
  Name: string
  Created: string
  Config: { Image: string; Cmd?: string[] | null; Entrypoint?: string[] | null; Labels?: Record<string, string> }
  State: { Status: string; Running: boolean; StartedAt: string; ExitCode: number; Health?: { Status: string } }
  HostConfig: { RestartPolicy?: { Name: string } }
  RestartCount: number
  Mounts?: { Type: string; Source: string; Destination: string; RW: boolean }[]
  NetworkSettings: { Networks?: Record<string, { IPAddress: string }>; Ports?: Record<string, { HostIp: string; HostPort: string }[] | null> }
}

const inspect = usePolling(() => api<Inspect>(nodePath(node.value, `containers/${id.value}`)), 5000)
const c = computed(() => inspect.data.value)
const name = computed(() => c.value?.Name.replace(/^\//, '') ?? id.value.slice(0, 12))
const running = computed(() => c.value?.State.Running ?? false)

const stats = ref<ContainerStats | null>(null)
let statsTimer: ReturnType<typeof setTimeout> | undefined
let alive = true
async function pollStats() {
  if (!alive) return
  if (running.value && document.visibilityState === 'visible') {
    stats.value = await api<ContainerStats>(nodePath(node.value, `containers/${id.value}/stats`)).catch(() => null)
  }
  statsTimer = setTimeout(pollStats, 3000)
}
onMounted(pollStats)
// Fetch right away once we learn the container is running, instead of waiting for the next tick.
watch(running, async (r) => {
  if (r) stats.value = await api<ContainerStats>(nodePath(node.value, `containers/${id.value}/stats`)).catch(() => null)
})
onBeforeUnmount(() => {
  alive = false
  clearTimeout(statsTimer)
})

const tabs = [
  { label: 'Logs', value: 'logs', icon: 'i-lucide-scroll-text' },
  { label: 'Console', value: 'console', icon: 'i-lucide-square-terminal' },
  { label: 'Details', value: 'details', icon: 'i-lucide-info' },
]
const tab = computed({
  get: () => (typeof route.query.tab === 'string' ? route.query.tab : 'logs'),
  set: (v) => router.replace({ query: { ...route.query, tab: v } }),
})

const busy = ref<string | null>(null)
async function act(action: string) {
  busy.value = action
  try {
    await api(nodePath(node.value, `containers/${id.value}/${action}`), { method: 'POST' })
    toast.add({ title: `${name.value}: ${action} done`, color: 'success', icon: 'i-lucide-circle-check' })
    await inspect.refresh()
  } catch (e) {
    toast.add({ title: `${action} failed`, description: apiError(e), color: 'error' })
  } finally {
    busy.value = null
  }
}

const shellCmd = ref('')
const shellUser = ref('')
const consoleUrl = computed(() => {
  const p = new URLSearchParams()
  if (shellCmd.value.trim()) p.set('cmd', shellCmd.value.trim())
  if (shellUser.value.trim()) p.set('user', shellUser.value.trim())
  const qs = p.toString()
  return nodeWsUrl(node.value, `containers/${id.value}/exec${qs ? `?${qs}` : ''}`)
})
const consoleRef = ref<{ connect: () => void } | null>(null)
const logsUrl = computed(() => nodeWsUrl(node.value, `containers/${id.value}/logs?tail=500`))

const ports = computed(() =>
  Object.entries(c.value?.NetworkSettings.Ports ?? {}).flatMap(([p, binds]) =>
    (binds ?? []).length ? (binds ?? []).map((b) => `${b.HostIp || '0.0.0.0'}:${b.HostPort} → ${p}`) : [`${p} (not published)`],
  ),
)
</script>

<template>
  <UDashboardPanel :id="`container-${id}`">
    <template #header>
      <UDashboardNavbar :title="name">
        <template #leading>
          <UDashboardSidebarCollapse />
          <UButton :to="`/nodes/${node}/containers`" icon="i-lucide-arrow-left" color="neutral" variant="ghost" aria-label="Back to containers" />
        </template>
        <template #trailing>
          <UBadge v-if="c" :color="stateColor(c.State.Status)" variant="subtle" :label="c.State.Status" />
          <UBadge v-if="c?.State.Health" :color="c.State.Health.Status === 'healthy' ? 'success' : 'warning'" variant="outline" :label="c.State.Health.Status" />
        </template>
        <template #right>
          <template v-if="c">
            <UButton v-if="!running" icon="i-lucide-play" label="Start" :loading="busy === 'start'" @click="act('start')" />
            <template v-else>
              <UButton icon="i-lucide-rotate-cw" label="Restart" color="neutral" variant="outline" :loading="busy === 'restart'" @click="act('restart')" />
              <UButton icon="i-lucide-square" label="Stop" color="neutral" variant="outline" :loading="busy === 'stop'" @click="act('stop')" />
            </template>
          </template>
        </template>
      </UDashboardNavbar>
    </template>

    <template #body>
      <UAlert v-if="inspect.error.value" color="error" variant="subtle" icon="i-lucide-circle-alert" :title="inspect.error.value" />

      <div v-if="c" class="grid gap-4 sm:grid-cols-2 xl:grid-cols-4">
        <StatCard title="CPU" icon="i-lucide-cpu" :value="running && stats ? formatPercent(stats.cpu_percent, 1) : '–'" :sub="running ? 'of one core = 100%' : 'not running'" />
        <StatCard
          title="Memory"
          icon="i-lucide-memory-stick"
          :value="running && stats ? formatBytes(stats.memory_used) : '–'"
          :sub="stats && running ? `limit ${formatBytes(stats.memory_limit)}` : undefined"
        />
        <StatCard title="Network I/O" icon="i-lucide-arrow-down-up" :value="running && stats ? `↓ ${formatBytes(stats.net_rx)}` : '–'" :sub="running && stats ? `↑ ${formatBytes(stats.net_tx)} since start` : undefined" />
        <StatCard title="Image" icon="i-lucide-package" :value="c.Config.Image.split('/').pop()!.split(':')[0]!" :sub="c.Config.Image" />
      </div>

      <UTabs v-model="tab" :items="tabs" :content="false" variant="link" class="w-full" />

      <div v-if="tab === 'logs'" class="h-[calc(100dvh-20rem)] min-h-80">
        <XTerm :key="logsUrl" :url="logsUrl" :interactive="false" />
      </div>

      <template v-else-if="tab === 'console'">
        <UAlert v-if="nodeInfo && !nodeInfo.features.container_exec" icon="i-lucide-lock" color="neutral" variant="subtle" title="Container consoles are turned off on this node" />
        <UAlert v-else-if="c && !running" icon="i-lucide-circle-pause" color="neutral" variant="subtle" title="Start the container to open a console" />
        <div v-else class="flex h-[calc(100dvh-20rem)] min-h-80 flex-col gap-2">
          <div class="flex flex-wrap items-end gap-2">
            <UFormField label="Command" class="w-64">
              <UInput v-model="shellCmd" placeholder="bash, or sh if missing" class="w-full font-mono" />
            </UFormField>
            <UFormField label="User" class="w-40">
              <UInput v-model="shellUser" placeholder="default" class="w-full font-mono" />
            </UFormField>
            <UButton icon="i-lucide-plug" label="Open" color="neutral" variant="outline" @click="consoleRef?.connect()" />
          </div>
          <div class="min-h-0 flex-1">
            <XTerm ref="consoleRef" :url="consoleUrl" :auto-connect="true" />
          </div>
        </div>
      </template>

      <UCard v-else-if="tab === 'details' && c">
        <dl class="grid gap-x-6 gap-y-3 text-sm sm:grid-cols-[10rem_1fr]">
          <dt class="text-muted">ID</dt>
          <dd class="font-mono break-all">{{ id }}</dd>
          <dt class="text-muted">Command</dt>
          <dd class="font-mono break-all">{{ [...(c.Config.Entrypoint ?? []), ...(c.Config.Cmd ?? [])].join(' ') || '–' }}</dd>
          <dt class="text-muted">Created</dt>
          <dd>{{ new Date(c.Created).toLocaleString() }}</dd>
          <dt class="text-muted">Started</dt>
          <dd>{{ running ? new Date(c.State.StartedAt).toLocaleString() : `exited with code ${c.State.ExitCode}` }}</dd>
          <dt class="text-muted">Restart policy</dt>
          <dd>{{ c.HostConfig.RestartPolicy?.Name || 'no' }} · restarted {{ c.RestartCount }}×</dd>
          <dt class="text-muted">Ports</dt>
          <dd class="font-mono">
            <div v-for="p in ports" :key="p">{{ p }}</div>
            <span v-if="!ports.length">–</span>
          </dd>
          <dt class="text-muted">Networks</dt>
          <dd class="font-mono">
            <div v-for="(n, k) in c.NetworkSettings.Networks ?? {}" :key="k">{{ k }} {{ n.IPAddress }}</div>
          </dd>
          <dt class="text-muted">Mounts</dt>
          <dd class="font-mono text-xs">
            <div v-for="m in c.Mounts ?? []" :key="m.Destination" class="break-all">
              {{ m.Source || m.Type }} → {{ m.Destination }} <span class="text-muted">({{ m.RW ? 'rw' : 'ro' }})</span>
            </div>
            <span v-if="!c.Mounts?.length">–</span>
          </dd>
          <template v-if="c.Config.Labels?.['com.docker.compose.project']">
            <dt class="text-muted">Compose</dt>
            <dd>{{ c.Config.Labels['com.docker.compose.project'] }} / {{ c.Config.Labels['com.docker.compose.service'] }}</dd>
          </template>
        </dl>
      </UCard>
    </template>
  </UDashboardPanel>
</template>
