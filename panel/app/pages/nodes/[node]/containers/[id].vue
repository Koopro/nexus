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
  Id: string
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

const copied = ref(false)
async function copy(text: string) {
  await navigator.clipboard?.writeText(text)
  copied.value = true
  setTimeout(() => (copied.value = false), 1500)
}
const fullId = computed(() => inspect.data.value?.Id ?? id.value)
const memPct = computed(() => (stats.value?.memory_limit ? percentOf(stats.value.memory_used, stats.value.memory_limit) : 0))

const busy = ref<string | null>(null)
const busyLabel: Record<string, string> = { start: 'Starting…', stop: 'Stopping…', restart: 'Restarting…' }
const doneLabel: Record<string, string> = { start: 'started', stop: 'stopped', restart: 'restarted' }
async function act(action: string) {
  if (busy.value) return
  busy.value = action
  try {
    await api(nodePath(node.value, `containers/${id.value}/${action}`), { method: 'POST' })
    await inspect.refresh()
    toast.add({ title: `${name.value} ${doneLabel[action] ?? action}`, color: 'success', icon: 'i-lucide-circle-check', duration: 2500 })
  } catch (e) {
    toast.add({ title: `Couldn't ${action} ${name.value}`, description: apiError(e), color: 'error' })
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
      <UDashboardNavbar :ui="{ title: 'gap-2.5' }">
        <template #leading>
          <UDashboardSidebarCollapse />
        </template>
        <template #title>
          <NuxtLink :to="`/nodes/${node}/containers`" class="font-normal text-muted hover:text-default">Containers</NuxtLink>
          <UIcon name="i-lucide-chevron-right" class="size-4 text-dimmed" />
          <StatusDot v-if="c" :status="running ? 'ok' : c.State.ExitCode && ![0, 137, 143].includes(c.State.ExitCode) ? 'error' : 'idle'" :live="running" />
          <span class="truncate">{{ name }}</span>
          <UBadge v-if="c?.State.Health" :color="c.State.Health.Status === 'healthy' ? 'success' : 'warning'" variant="subtle" size="sm" :label="c.State.Health.Status" />
        </template>
        <template #right>
          <template v-if="c">
            <UButton v-if="!running" icon="i-lucide-play" label="Start" :loading="busy === 'start'" @click="act('start')" />
            <template v-else>
              <UButton icon="i-lucide-rotate-cw" label="Restart" color="neutral" variant="outline" :loading="busy === 'restart'" :disabled="!!busy" @click="act('restart')" />
              <UButton icon="i-lucide-square" label="Stop" color="neutral" variant="ghost" :loading="busy === 'stop'" :disabled="!!busy" @click="act('stop')" />
            </template>
          </template>
        </template>
      </UDashboardNavbar>
      <UDashboardToolbar class="py-0">
        <UTabs v-model="tab" :items="tabs" :content="false" variant="link" color="neutral" class="-mb-px" :ui="{ trigger: 'py-3' }" />
      </UDashboardToolbar>
    </template>

    <template #body>
      <div class="mx-auto flex h-full w-full max-w-7xl flex-col gap-4">
      <UAlert v-if="inspect.error.value" color="error" variant="subtle" icon="i-lucide-circle-alert" :title="inspect.error.value" />

      <dl v-if="c" class="flex flex-wrap gap-x-10 gap-y-3 text-sm [&_dt]:text-xs [&_dt]:text-muted [&_dd]:mt-0.5">
        <div>
          <dt class="text-muted">Status</dt>
          <dd class="font-medium" :title="running ? new Date(c.State.StartedAt).toLocaleString() : undefined">
            {{ busy ? busyLabel[busy] : running ? `Up ${formatUptime((Date.now() - Date.parse(c.State.StartedAt)) / 1000)}` : `Exited with code ${c.State.ExitCode}` }}
          </dd>
        </div>
        <div v-if="running">
          <dt class="text-muted">CPU</dt>
          <dd class="num font-medium">{{ stats ? formatPercent(stats.cpu_percent, 1) : '…' }}</dd>
        </div>
        <div v-if="running">
          <dt class="text-muted">Memory</dt>
          <dd class="num font-medium">
            {{ stats ? formatBytes(stats.memory_used) : '…' }}
            <span v-if="stats && memPct >= 1" class="font-normal text-dimmed">({{ formatPercent(memPct) }} of limit)</span>
          </dd>
        </div>
        <div v-if="running">
          <dt class="text-muted">Network</dt>
          <dd class="num font-medium">{{ stats ? `↓ ${formatBytes(stats.net_rx)}  ↑ ${formatBytes(stats.net_tx)}` : '…' }}</dd>
        </div>
        <div class="min-w-0">
          <dt class="text-muted">Image</dt>
          <dd class="truncate font-mono text-[13px]">{{ c.Config.Image }}</dd>
        </div>
      </dl>

      <div v-if="tab === 'logs'" class="min-h-80 flex-1">
        <XTerm :key="logsUrl" :url="logsUrl" :interactive="false" :end-text="running ? 'log stream closed' : 'end of logs, container stopped'" />
      </div>
      <template v-else-if="tab === 'console'">
        <UAlert v-if="nodeInfo && !nodeInfo.features.container_exec" icon="i-lucide-lock" color="neutral" variant="subtle" title="Container consoles are turned off on this node" />
        <div v-else-if="c && !running" class="rounded-xl border border-dashed border-default py-14 text-center">
          <p class="font-medium">{{ name }} isn't running</p>
          <p class="text-sm text-muted">Start it to open a console inside.</p>
          <UButton class="mt-4" icon="i-lucide-play" label="Start" :loading="busy === 'start'" @click="act('start')" />
        </div>
        <div v-else class="flex min-h-80 flex-1 flex-col">
          <XTerm ref="consoleRef" :url="consoleUrl" :auto-connect="true">
            <template #toolbar>
              <UPopover :content="{ align: 'start' }">
                <UButton size="xs" color="neutral" variant="ghost" icon="i-lucide-settings-2" :label="shellCmd || shellUser ? `${shellCmd || 'shell'}${shellUser ? ` as ${shellUser}` : ''}` : 'Shell options'" class="ml-2 text-zinc-400" />
                <template #content>
                  <form class="w-72 space-y-3 p-4" @submit.prevent="consoleRef?.connect()">
                    <UFormField label="Command" hint="Optional">
                      <UInput v-model="shellCmd" placeholder="bash, or sh if missing" class="w-full font-mono" />
                    </UFormField>
                    <UFormField label="User" hint="Optional">
                      <UInput v-model="shellUser" placeholder="image default" class="w-full font-mono" />
                    </UFormField>
                    <UButton type="submit" block label="Reconnect with these" />
                  </form>
                </template>
              </UPopover>
            </template>
          </XTerm>
        </div>
      </template>

      <UCard v-else-if="tab === 'details' && c" :ui="{ root: 'rounded-xl' }">
        <dl class="grid gap-x-6 gap-y-3 text-sm sm:grid-cols-[10rem_1fr]">
          <dt class="text-muted">ID</dt>
          <dd class="flex items-center gap-1 font-mono text-[13px]">
            <span class="truncate">{{ fullId.slice(0, 12) }}</span>
            <UTooltip :text="copied ? 'Copied' : 'Copy full ID'">
              <UButton size="xs" color="neutral" variant="ghost" :icon="copied ? 'i-lucide-check' : 'i-lucide-copy'" aria-label="Copy ID" @click="copy(fullId)" />
            </UTooltip>
          </dd>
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
      </div>
    </template>
  </UDashboardPanel>
</template>
