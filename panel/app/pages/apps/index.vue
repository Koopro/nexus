<script setup lang="ts">
import type { Job, StackRow } from '~/composables/docker'
import type { CatalogApp } from '~/utils/appCatalog'

/** Apps in plain words: what is installed, and what can be with one click. */
const { t } = useI18n()
const toast = useToast()
const { can } = useMe()
const { nodes } = useNodes()
const { list: fleet } = useFleet()

const node = ref('local')
const canManage = useCanManage(node)
const { info } = useNodeInfo(node)
const machine = computed(() => fleet.value.find((s) => s.node.id === node.value))
const host = computed(() => {
  const url = machine.value?.node.url
  try {
    return url ? new URL(url).hostname : location.hostname
  } catch {
    return location.hostname
  }
})

const data = usePolling(async () => {
  const asked = node.value
  const [s, jobs] = await Promise.all([
    api<{ stacks: StackRow[]; compose: object | null }>(nodePath(asked, 'stacks')),
    api<Job[]>(nodePath(asked, 'jobs')),
  ])
  return { node: asked, ...s, busy: jobs.filter((j) => j.state === 'running').map((j) => j.target) }
}, 4000)
watch(node, () => data.refresh())
const current = computed(() => (data.data.value?.node === node.value ? data.data.value : null))
const noDocker = computed(() => !!info.value && (!info.value.docker || current.value?.compose === null))

type State = 'busy' | 'running' | 'partly' | 'stopped'
interface Installed { app: CatalogApp; state: State; url: string | null; managed: boolean }
const installed = computed<Installed[]>(() =>
  APP_CATALOG.flatMap((app) => {
    const s = current.value?.stacks.find((x) => x.name === app.id)
    if (!s) return []
    const own = (machine.value?.containers ?? []).filter((c) => c.compose_project === app.id)
    // Restarting over and over, or failing its own check, is not "running" to anyone.
    const sick = own.some((c) => c.state === 'restarting' || c.status.includes('(unhealthy)'))
    const state: State = current.value!.busy.includes(`stack:${app.id}`) ? 'busy' : sick ? 'partly' : !s.running ? 'stopped' : s.running < s.total ? 'partly' : 'running'
    // The published port from Docker, or the fixed one of apps on the machine's own network.
    const ports = own.flatMap((c) => c.ports)
    const port = ports.find((p) => p.endsWith('/tcp'))?.split('→')[0] ?? (app.fixedPort ? app.port : null)
    return [{ app, state, managed: s.managed, url: port && s.running ? `${app.noWeb ? '' : 'http://'}${host.value}:${port}` : null }]
  }),
)
const available = computed(() => APP_CATALOG.filter((a) => !installed.value.some((i) => i.app.id === a.id)))

const picked = ref<CatalogApp | null>(null)
const removing = ref<CatalogApp | null>(null)
const sure = ref(false)
watch(removing, () => (sure.value = false))

async function act(app: CatalogApp, action: 'start' | 'stop' | 'deploy' | 'update') {
  try {
    await api(nodePath(node.value, `stacks/${app.id}/${action}`), { method: 'POST', body: {} })
    await data.refresh()
  } catch (e) {
    toast.add({ title: t('apps.actionFailed', { app: app.name }), description: apiError(e), color: 'error' })
  }
}
// `deploy` also brings back what is missing after a failed install; it needs Nexus's own compose file.
const start = (i: Installed) => act(i.app, i.managed ? 'deploy' : 'start')
async function remove() {
  const app = removing.value
  if (!app) return
  removing.value = null
  try {
    await api(nodePath(node.value, `stacks/${app.id}?volumes=true`), { method: 'DELETE' })
    await data.refresh()
  } catch (e) {
    toast.add({ title: t('apps.actionFailed', { app: app.name }), description: apiError(e), color: 'error' })
  }
}
const menu = (i: Installed) => [
  [
    i.state === 'stopped'
      ? { label: t('apps.start'), icon: 'i-lucide-play', onSelect: () => start(i) }
      : { label: t('apps.stop'), icon: 'i-lucide-square', onSelect: () => act(i.app, 'stop') },
    { label: t('apps.update'), icon: 'i-lucide-refresh-cw', onSelect: () => act(i.app, 'update') },
    { label: t('apps.details'), icon: 'i-lucide-layers', to: `/nodes/${node.value}/stacks/${i.app.id}` },
  ],
  [{ label: t('apps.remove'), icon: 'i-lucide-trash-2', color: 'error' as const, onSelect: () => void (removing.value = i.app) }],
]
const dot = { busy: 'loading', running: 'ok', partly: 'warning', stopped: 'idle' } as const
const dockerCommand = 'curl -fsSL https://get.docker.com | sudo sh && sudo systemctl restart nexus'
</script>

<template>
  <UDashboardPanel id="apps">
    <template #header>
      <UDashboardNavbar :title="t('apps.title')">
        <template #leading><UDashboardSidebarCollapse /></template>
        <template v-if="nodes.length > 1" #right>
          <USelect v-model="node" :items="nodes.map((n) => ({ label: n.name, value: n.id }))" :aria-label="t('apps.where')" icon="i-lucide-server" />
        </template>
      </UDashboardNavbar>
    </template>
    <template #body>
      <div class="mx-auto w-full max-w-5xl space-y-10 py-2">
        <div v-if="noDocker" class="rounded-xl border border-default p-6">
          <h2 class="font-semibold">{{ t('apps.noDocker') }}</h2>
          <p class="mt-1 text-sm text-muted">{{ t('apps.noDockerHow') }}</p>
          <pre class="mt-3 select-all overflow-x-auto rounded-lg bg-elevated px-3 py-2 font-mono text-xs">{{ dockerCommand }}</pre>
        </div>
        <UAlert v-else-if="data.error.value && !current" color="error" variant="subtle" icon="i-lucide-circle-alert" :title="data.error.value" />
        <template v-else>
          <section v-if="installed.length">
            <h2 class="text-2xl font-semibold tracking-tight">{{ t('apps.yours') }}</h2>
            <ul class="mt-4 divide-y divide-default rounded-xl border border-default">
              <li v-for="i in installed" :key="i.app.id" class="flex items-center gap-3 px-4 py-3">
                <AppIcon :icon="i.app.id" :name="i.app.name" />
                <div class="min-w-0 flex-1">
                  <p class="truncate font-medium">{{ i.app.name }}</p>
                  <p class="flex items-center gap-2 text-sm text-muted">
                    <StatusDot :status="dot[i.state]" :label="t(`apps.state.${i.state}`)" />
                    <span class="truncate">{{ t(`apps.state.${i.state}`) }}<template v-if="i.app.noWeb && i.url"> · <span class="select-all font-mono text-xs">{{ i.url }}</span></template></span>
                  </p>
                </div>
                <UButton v-if="i.url && !i.app.noWeb" :to="i.url" target="_blank" :label="t('apps.open')" trailing-icon="i-lucide-external-link" color="neutral" variant="outline" />
                <UButton v-else-if="i.state === 'stopped' && canManage && can('operator')" :label="t('apps.start')" color="neutral" variant="outline" @click="start(i)" />
                <UDropdownMenu v-if="canManage && can('operator')" :items="menu(i)">
                  <UButton icon="i-lucide-ellipsis-vertical" color="neutral" variant="ghost" :disabled="i.state === 'busy'" :aria-label="t('apps.more', { app: i.app.name })" />
                </UDropdownMenu>
              </li>
            </ul>
            <p class="mt-3 text-sm text-muted">
              <i18n-t keypath="apps.backupHint"><template #link><NuxtLink to="/backups" class="text-primary hover:underline">{{ t('apps.backupLink') }}</NuxtLink></template></i18n-t>
            </p>
          </section>

          <section v-if="available.length">
            <h2 class="text-2xl font-semibold tracking-tight">{{ t(installed.length ? 'apps.more2' : 'apps.first') }}</h2>
            <p class="mt-1 text-muted">{{ t('apps.intro') }}</p>
            <ul class="mt-5 grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
              <li v-for="a in available" :key="a.id" class="flex flex-col rounded-xl border border-default p-4">
                <div class="flex items-center gap-3">
                  <AppIcon :icon="a.id" :name="a.name" />
                  <h3 class="font-medium">{{ a.name }}</h3>
                </div>
                <p class="mt-2 flex-1 text-sm text-muted">{{ t(`apps.catalog.${a.id}.text`) }}</p>
                <UButton class="mt-4 self-start" :label="t('apps.install')" icon="i-lucide-download" color="neutral" variant="outline" size="sm" :disabled="!current || !canManage || !can('operator')" :aria-label="t('apps.installTitle', { app: a.name })" @click="picked = a" />
              </li>
            </ul>
          </section>
        </template>
      </div>

      <AppInstall :app="picked" :node="node" :host="host" :memory="machine?.system?.memory.total ?? 0" @close="picked = null" @changed="data.refresh()" />

      <UModal :open="!!removing" :title="t('apps.removeTitle', { app: removing?.name })" @update:open="(o: boolean) => !o && (removing = null)">
        <template #body>
          <p>{{ t('apps.removeText') }}</p>
          <p class="mt-2 text-sm text-muted">{{ t('apps.removeKeep') }}</p>
          <UCheckbox v-model="sure" class="mt-4" :label="t('apps.removeSure')" />
        </template>
        <template #footer>
          <div class="flex w-full justify-end gap-2">
            <UButton color="neutral" variant="ghost" :label="t('common.cancel')" @click="removing = null" />
            <UButton color="error" :label="t('apps.remove')" :disabled="!sure" @click="remove" />
          </div>
        </template>
      </UModal>
    </template>
  </UDashboardPanel>
</template>
