<script setup lang="ts">
import type { DropdownMenuItem } from '@nuxt/ui'
import type { UpdateScope } from '~/utils/updatePreflight'
import type { ContainerStats } from '~/composables/types'

const route = useRoute()
const router = useRouter()
const node = computed(() => String(route.params.node))
const id = computed(() => String(route.params.id))
const { info: nodeInfo } = useNodeInfo(node)
const toast = useToast()
const { t } = useI18n()
const { can } = useMe()
const canManage = useCanManage(node)
const { can } = useMe()
const updateScope = shallowRef<UpdateScope | null>(null)
const canUpdate = computed(() => canManage.value && can('operator') && !!c.value)

const runner = useJobRunner(node)

// Docker inspect output; only the fields shown below are read.
interface Inspect {
  Id: string
  Name: string
  Created: string
  Config: { Image: string; Cmd?: string[] | null; Entrypoint?: string[] | null; Labels?: Record<string, string> }
  State: { Status: string; Running: boolean; StartedAt: string; ExitCode: number; Health?: { Status: string } }
  HostConfig: { RestartPolicy?: { Name: string } }
  RestartCount: number
  Mounts?: { Type: string; Name?: string; Source: string; Destination: string; RW: boolean }[]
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

const tabs = computed(() => [
  { label: t('docker.detail.tabs.logs'), value: 'logs', icon: 'i-lucide-scroll-text' },
  { label: t('docker.detail.tabs.console'), value: 'console', icon: 'i-lucide-square-terminal' },
  { label: t('docker.detail.tabs.details'), value: 'details', icon: 'i-lucide-info' },
  ...(can('viewer') ? [{ label: t('passport.tab'), value: 'passport', icon: 'i-lucide-file-text' }] : []),
])
const tab = computed({
  get: () => (typeof route.query.tab === 'string' ? route.query.tab : 'logs'),
  set: (v) => router.replace({ query: { ...route.query, tab: v } }),
})

const copied = ref(false)
async function copy(text: string) {
  if (!(await copyText(text))) return
  copied.value = true
  setTimeout(() => (copied.value = false), 1500)
}
const fullId = computed(() => inspect.data.value?.Id ?? id.value)
const memPct = computed(() => (stats.value?.memory_limit ? percentOf(stats.value.memory_used, stats.value.memory_limit) : 0))

const busy = ref<string | null>(null)
async function act(action: string) {
  if (busy.value) return
  busy.value = action
  try {
    await api(nodePath(node.value, `containers/${id.value}/${action}`), { method: 'POST' })
    await inspect.refresh()
    toast.add({ title: t(`docker.containers.did.${action}`, { name: name.value }), color: 'success', icon: 'i-lucide-circle-check', duration: 2500 })
  } catch (e) {
    toast.add({ title: t(`docker.containers.failed.${action}`, { name: name.value }), description: apiError(e), color: 'error' })
  } finally {
    busy.value = null
  }
}

const stack = computed(() => c.value?.Config.Labels?.['com.docker.compose.project'] ?? null)
const service = computed(() => c.value ? serviceKey(c.value.Id, stack.value, c.value.Config.Labels?.['com.docker.compose.service']) : null)
const volumes = computed(() => (c.value?.Mounts ?? []).flatMap(m => m.Type === 'volume' && m.Name ? [{ name: m.Name, destination: m.Destination }] : []))
const removeOpen = ref(false)
const removeVolumes = ref(false)
const renameOpen = ref(false)
const newName = ref('')
const manageBusy = ref(false)
const menu = computed<DropdownMenuItem[][]>(() => [
  [
    { label: t('docker.containers.edit'), icon: 'i-lucide-pencil', to: `/nodes/${node.value}/containers/new?edit=${fullId.value}` },
    { label: t('docker.containers.duplicate'), icon: 'i-lucide-copy-plus', to: `/nodes/${node.value}/containers/new?copy=${fullId.value}` },
    { label: t('docker.containers.update'), icon: 'i-lucide-arrow-up-circle', disabled: !canUpdate.value, onSelect: () => { updateScope.value = { kind: 'container', id: fullId.value } } },
    { label: t('docker.containers.rename'), icon: 'i-lucide-text-cursor-input', onSelect: () => { newName.value = name.value; renameOpen.value = true } },
  ],
  ...(stack.value ? [[{ label: t('docker.containers.openStack'), icon: 'i-lucide-layers', to: `/nodes/${node.value}/stacks/${stack.value}` }]] : []),
  [{ label: t('docker.remove'), icon: 'i-lucide-trash-2', color: 'error' as const, onSelect: () => { removeVolumes.value = false; removeOpen.value = true } }],
])
function update() {
  const scope = updateScope.value
  updateScope.value = null
  if (!canUpdate.value || scope?.kind !== 'container' || scope.id !== fullId.value) return
  runner.start(`containers/${fullId.value}/recreate`, { pull: true }, (j) => {
    const id = j.result?.id as string | undefined
    if (j.state === 'ok' && id && id !== fullId.value) navigateTo(`/nodes/${node.value}/containers/${id}`, { replace: true })
    else inspect.refresh()
  })
}
async function remove() {
  manageBusy.value = true
  try {
    await api(nodePath(node.value, `containers/${fullId.value}?force=true&volumes=${removeVolumes.value}`), { method: 'DELETE' })
    toast.add({ title: t('docker.removed', { name: name.value }), color: 'success', icon: 'i-lucide-circle-check', duration: 2500 })
    removeOpen.value = false
    await navigateTo(`/nodes/${node.value}/containers`)
  } catch (e) {
    toast.add({ title: t('docker.job.failed'), description: apiError(e), color: 'error' })
  } finally {
    manageBusy.value = false
  }
}
async function rename() {
  manageBusy.value = true
  try {
    await api(nodePath(node.value, `containers/${fullId.value}/rename`), { method: 'POST', body: { name: newName.value } })
    renameOpen.value = false
    await inspect.refresh()
  } catch (e) {
    toast.add({ title: t('docker.job.failed'), description: apiError(e), color: 'error' })
  } finally {
    manageBusy.value = false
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
    (binds ?? []).length ? (binds ?? []).map((b) => `${b.HostIp || '0.0.0.0'}:${b.HostPort} → ${p}`) : [t('docker.detail.notPublished', { port: p })],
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
          <!-- Phones: a back arrow instead of the full trail, so the name has room. -->
          <UButton :to="`/nodes/${node}/containers`" icon="i-lucide-arrow-left" color="neutral" variant="ghost" size="sm" class="-ml-1.5 sm:hidden" :aria-label="t('node.tabs.containers')" />
          <NuxtLink :to="`/nodes/${node}/containers`" class="font-normal text-muted hover:text-default max-sm:hidden">{{ t('node.tabs.containers') }}</NuxtLink>
          <UIcon name="i-lucide-chevron-right" class="size-4 text-dimmed max-sm:hidden" />
          <StatusDot v-if="c" :status="running ? 'ok' : c.State.ExitCode && ![0, 137, 143].includes(c.State.ExitCode) ? 'error' : 'idle'" :live="running" />
          <span class="truncate">{{ name }}</span>
          <UBadge v-if="c?.State.Health" :color="c.State.Health.Status === 'healthy' ? 'success' : 'warning'" variant="subtle" size="sm" :label="c.State.Health.Status" />
        </template>
        <template #right>
          <template v-if="c">
            <UButton v-if="!running" icon="i-lucide-play" :label="t('docker.containers.start')" :loading="busy === 'start'" @click="act('start')" />
            <template v-else>
              <UButton icon="i-lucide-rotate-cw" :label="t('docker.containers.restart')" color="neutral" variant="outline" :loading="busy === 'restart'" :disabled="!!busy" @click="act('restart')" />
              <UButton icon="i-lucide-square" :label="t('docker.containers.stop')" color="neutral" variant="ghost" :loading="busy === 'stop'" :disabled="!!busy" @click="act('stop')" />
            </template>
            <UDropdownMenu v-if="canManage" :items="menu" :content="{ align: 'end' }">
              <UButton icon="i-lucide-ellipsis" color="neutral" variant="ghost" :aria-label="t('docker.containers.more')" />
            </UDropdownMenu>
          </template>
        </template>
      </UDashboardNavbar>
      <UDashboardToolbar class="overflow-x-auto overflow-y-hidden py-0">
        <UTabs v-model="tab" :items="tabs" :content="false" variant="link" color="neutral" class="-mb-px" :ui="{ trigger: 'px-2 py-3 sm:px-2.5', leadingIcon: 'hidden sm:inline-block' }" />
      </UDashboardToolbar>
    </template>

    <template #body>
      <div class="mx-auto flex h-full w-full max-w-7xl flex-col gap-4">
      <UAlert v-if="inspect.error.value" color="error" variant="subtle" icon="i-lucide-circle-alert" :title="inspect.error.value" />

      <dl v-if="c" class="flex flex-wrap gap-x-10 gap-y-3 text-sm [&_dt]:text-xs [&_dt]:text-muted [&_dd]:mt-0.5">
        <div>
          <dt class="text-muted">{{ t('docker.detail.status') }}</dt>
          <dd class="font-medium" :title="running ? new Date(c.State.StartedAt).toLocaleString() : undefined">
            {{ busy ? t(`docker.detail.busy.${busy}`) : running ? t('docker.detail.upFor', { time: formatUptime((Date.now() - Date.parse(c.State.StartedAt)) / 1000) }) : t('docker.detail.exited', { code: c.State.ExitCode }) }}
          </dd>
        </div>
        <div v-if="running">
          <dt class="text-muted">{{ t('docker.detail.cpu') }}</dt>
          <dd class="num font-medium">{{ stats ? formatPercent(stats.cpu_percent, 1) : '…' }}</dd>
        </div>
        <div v-if="running">
          <dt class="text-muted">{{ t('docker.detail.memory') }}</dt>
          <dd class="num font-medium">
            {{ stats ? formatBytes(stats.memory_used) : '…' }}
            <span v-if="stats && memPct >= 1" class="font-normal text-dimmed">{{ t('docker.detail.ofLimit', { pct: formatPercent(memPct) }) }}</span>
          </dd>
        </div>
        <div v-if="running">
          <dt class="text-muted">{{ t('docker.detail.network') }}</dt>
          <dd class="num font-medium">{{ stats ? `↓ ${formatBytes(stats.net_rx)}  ↑ ${formatBytes(stats.net_tx)}` : '…' }}</dd>
        </div>
        <div class="min-w-0">
          <dt class="text-muted">{{ t('docker.detail.image') }}</dt>
          <dd class="truncate font-mono text-[13px]">{{ c.Config.Image }}</dd>
        </div>
      </dl>

      <div v-if="tab === 'logs'" class="min-h-80 flex-1">
        <XTerm :key="logsUrl" :url="logsUrl" :interactive="false" :end-text="running ? t('docker.detail.logsClosed') : t('docker.detail.logsEnded')" />
      </div>
      <template v-else-if="tab === 'console'">
        <UAlert v-if="nodeInfo && !nodeInfo.features.container_exec" icon="i-lucide-lock" color="neutral" variant="subtle" :title="t('docker.detail.consoleOff')" />
        <div v-else-if="c && !running" class="rounded-xl border border-dashed border-default py-14 text-center">
          <p class="font-medium">{{ t('docker.detail.notRunning', { name }) }}</p>
          <p class="text-sm text-muted">{{ t('docker.detail.startToConsole') }}</p>
          <UButton class="mt-4" icon="i-lucide-play" :label="t('docker.containers.start')" :loading="busy === 'start'" @click="act('start')" />
        </div>
        <div v-else class="flex min-h-80 flex-1 flex-col">
          <XTerm ref="consoleRef" :url="consoleUrl" :auto-connect="true">
            <template #toolbar>
              <UPopover :content="{ align: 'start' }">
                <UButton size="xs" color="neutral" variant="ghost" icon="i-lucide-settings-2" :label="shellCmd || shellUser ? (shellUser ? t('docker.detail.shellAs', { cmd: shellCmd || 'shell', user: shellUser }) : shellCmd) : t('docker.detail.shellOptions')" class="ml-2 text-zinc-400" />
                <template #content>
                  <form class="w-72 space-y-3 p-4" @submit.prevent="consoleRef?.connect()">
                    <UFormField :label="t('docker.detail.command')" :hint="t('docker.detail.optional')">
                      <UInput v-model="shellCmd" :placeholder="t('docker.detail.commandPlaceholder')" class="w-full font-mono" />
                    </UFormField>
                    <UFormField :label="t('docker.detail.user')" :hint="t('docker.detail.optional')">
                      <UInput v-model="shellUser" :placeholder="t('docker.detail.userPlaceholder')" class="w-full font-mono" />
                    </UFormField>
                    <UButton type="submit" block :label="t('docker.detail.reconnectWith')" />
                  </form>
                </template>
              </UPopover>
            </template>
          </XTerm>
        </div>
      </template>

      <template v-else-if="tab === 'passport' && can('viewer')">
        <LazyServicePassport v-if="service && c && !inspect.error.value" :key="`${node}:${service}`" :node="node" :service="service" :stack="stack" :volumes="volumes" :mounts-known="Array.isArray(c.Mounts)" />
        <USkeleton v-else-if="inspect.loading.value" class="h-28 rounded-xl" />
        <UAlert v-else-if="!inspect.error.value" color="warning" variant="subtle" icon="i-lucide-triangle-alert" :title="t('passport.loadFailed')" />
      </template>

      <UCard v-else-if="tab === 'details' && c" :ui="{ root: 'rounded-xl' }">
        <dl class="grid gap-x-6 gap-y-3 text-sm sm:grid-cols-[10rem_1fr]">
          <dt class="text-muted">{{ t('docker.detail.id') }}</dt>
          <dd class="flex items-center gap-1 font-mono text-[13px]">
            <span class="truncate">{{ fullId.slice(0, 12) }}</span>
            <UTooltip :text="copied ? t('common.copied') : t('docker.detail.copyId')">
              <UButton size="xs" color="neutral" variant="ghost" :icon="copied ? 'i-lucide-check' : 'i-lucide-copy'" :aria-label="t('docker.detail.copyId')" @click="copy(fullId)" />
            </UTooltip>
          </dd>
          <dt class="text-muted">{{ t('docker.detail.command') }}</dt>
          <dd class="font-mono break-all">{{ [...(c.Config.Entrypoint ?? []), ...(c.Config.Cmd ?? [])].join(' ') || '–' }}</dd>
          <dt class="text-muted">{{ t('docker.detail.created') }}</dt>
          <dd>{{ new Date(c.Created).toLocaleString() }}</dd>
          <dt class="text-muted">{{ t('docker.detail.started') }}</dt>
          <dd>{{ running ? new Date(c.State.StartedAt).toLocaleString() : t('docker.detail.exitedLower', { code: c.State.ExitCode }) }}</dd>
          <dt class="text-muted">{{ t('docker.detail.restartPolicy') }}</dt>
          <dd>{{ t('docker.detail.restartedTimes', { policy: c.HostConfig.RestartPolicy?.Name || 'no', n: c.RestartCount }) }}</dd>
          <dt class="text-muted">{{ t('docker.detail.ports') }}</dt>
          <dd class="font-mono">
            <div v-for="p in ports" :key="p">{{ p }}</div>
            <span v-if="!ports.length">–</span>
          </dd>
          <dt class="text-muted">{{ t('docker.detail.networks') }}</dt>
          <dd class="font-mono">
            <div v-for="(n, k) in c.NetworkSettings.Networks ?? {}" :key="k">{{ k }} {{ n.IPAddress }}</div>
          </dd>
          <dt class="text-muted">{{ t('docker.detail.mounts') }}</dt>
          <dd class="font-mono text-xs">
            <div v-for="m in c.Mounts ?? []" :key="m.Destination" class="break-all">
              {{ m.Source || m.Type }} → {{ m.Destination }} <span class="text-muted">({{ m.RW ? 'rw' : 'ro' }})</span>
            </div>
            <span v-if="!c.Mounts?.length">–</span>
          </dd>
          <template v-if="c.Config.Labels?.['com.docker.compose.project']">
            <dt class="text-muted">{{ t('docker.detail.composeLabel') }}</dt>
            <dd>
              <NuxtLink :to="`/nodes/${node}/stacks/${c.Config.Labels['com.docker.compose.project']}`" class="text-primary hover:underline">{{ c.Config.Labels['com.docker.compose.project'] }}</NuxtLink>
              / {{ c.Config.Labels['com.docker.compose.service'] }}
            </dd>
          </template>
        </dl>
      </UCard>
      </div>
      <UpdatePreflight :node="node" :scope="updateScope" :enabled="canUpdate" @close="updateScope = null" @confirm="update" />
      <JobModal v-model:open="runner.open.value" :node="node" :job="runner.job.value" @finished="runner.finished" />
      <UModal v-model:open="removeOpen" :title="t('docker.containers.removeTitle', { name })">
        <template #body>
          <p class="text-sm text-muted">
            <template v-if="running">{{ t('docker.containers.removeRunning') }} </template>{{ t('docker.containers.removeNote') }}
          </p>
          <p v-if="stack" class="mt-2 text-sm text-warning">{{ t('docker.containers.composeNote', { stack }) }}</p>
          <UCheckbox v-model="removeVolumes" class="mt-4" :label="t('docker.containers.removeVolumes')" />
        </template>
        <template #footer>
          <div class="flex w-full justify-end gap-2">
            <UButton color="neutral" variant="ghost" :label="t('common.cancel')" @click="removeOpen = false" />
            <UButton color="error" :loading="manageBusy" :label="t('docker.remove')" @click="remove" />
          </div>
        </template>
      </UModal>
      <UModal v-model:open="renameOpen" :title="t('docker.containers.renameTitle', { name })">
        <template #body>
          <form id="rename" @submit.prevent="rename">
            <UFormField :label="t('docker.containers.newName')">
              <UInput v-model="newName" autofocus class="w-full font-mono" />
            </UFormField>
          </form>
        </template>
        <template #footer>
          <div class="flex w-full justify-end gap-2">
            <UButton color="neutral" variant="ghost" :label="t('common.cancel')" @click="renameOpen = false" />
            <UButton type="submit" form="rename" :loading="manageBusy" :disabled="!newName.trim() || newName === name" :label="t('common.save')" />
          </div>
        </template>
      </UModal>
    </template>
  </UDashboardPanel>
</template>
