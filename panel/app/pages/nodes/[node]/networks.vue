<script setup lang="ts">
import type { Container } from '~/composables/types'
import type { NetworkRow } from '~/composables/docker'

const route = useRoute()
const node = computed(() => String(route.params.node))
const { t } = useI18n()
const toast = useToast()
const canManage = useCanManage(node)

const nets = usePolling(() => api<NetworkRow[]>(nodePath(node.value, 'networks')), 10000)
const busy = ref(false)

async function call(path: string, method: 'POST' | 'DELETE', body?: Record<string, unknown>) {
  busy.value = true
  try {
    const r = await api<Record<string, unknown>>(nodePath(node.value, path), { method, body })
    nets.refresh()
    return r
  } catch (e) {
    toast.add({ title: t('docker.job.failed'), description: apiError(e), color: 'error' })
    return null
  } finally {
    busy.value = false
  }
}

const createOpen = ref(false)
const blank = () => ({ name: '', driver: 'bridge', subnet: '', gateway: '', ip_range: '', parent: '', internal: false, attachable: false, ipv6: false })
const form = ref(blank())
const drivers = ['bridge', 'macvlan', 'ipvlan', 'overlay']
async function create() {
  if (await call('networks', 'POST', form.value)) {
    createOpen.value = false
    form.value = blank()
  }
}

const removeTarget = ref<NetworkRow | null>(null)
async function remove() {
  const n = removeTarget.value
  if (n && (await call(`networks/${n.id}`, 'DELETE'))) {
    toast.add({ title: t('docker.removed', { name: n.name }), color: 'success', icon: 'i-lucide-circle-check', duration: 2500 })
    removeTarget.value = null
  }
}
async function prune() {
  const r = await call('networks/prune', 'POST', {})
  if (r) toast.add({ title: t('docker.networks.pruned', { n: Number(r.removed ?? 0) }), color: 'success', icon: 'i-lucide-sparkles' })
}

// Connect a container
const connectTo = ref<NetworkRow | null>(null)
const connectForm = ref({ container: '', ip: '' })
const containers = ref<Container[]>([])
watch(connectTo, async (n) => {
  if (n) containers.value = await api<Container[]>(nodePath(node.value, 'containers')).catch(() => [])
})
const containerItems = computed(() => containers.value.filter((c) => !connectTo.value?.containers.includes(c.name)).map((c) => c.name))
async function connect() {
  const n = connectTo.value
  if (n && (await call(`networks/${n.id}/connect`, 'POST', connectForm.value))) {
    connectTo.value = null
    connectForm.value = { container: '', ip: '' }
  }
}
async function disconnect(n: NetworkRow, container: string) {
  await call(`networks/${n.id}/disconnect`, 'POST', { container })
}
</script>

<template>
  <UDashboardPanel :id="`networks-${node}`">
    <template #header>
      <NodeShell :node="node">
        <template #right>
          <template v-if="canManage">
            <UButton icon="i-lucide-sparkles" color="neutral" variant="ghost" :label="t('docker.networks.prune')" class="hidden sm:inline-flex" :loading="busy" @click="prune" />
            <UButton icon="i-lucide-plus" :label="t('docker.networks.new')" @click="createOpen = true" />
          </template>
        </template>
      </NodeShell>
    </template>

    <template #body>
      <div class="mx-auto w-full max-w-7xl space-y-5">
        <UAlert v-if="!canManage" color="neutral" variant="subtle" icon="i-lucide-lock" :title="t('docker.manageOff')" />
        <UAlert v-if="nets.error.value" color="error" variant="subtle" icon="i-lucide-circle-alert" :title="nets.error.value" />
        <div v-else-if="nets.loading.value" class="space-y-2">
          <USkeleton v-for="i in 4" :key="i" class="h-16 rounded-lg" />
        </div>
        <ul v-else class="divide-y divide-default overflow-hidden rounded-xl border border-default">
          <li v-for="n in nets.data.value ?? []" :key="n.id" class="group px-4 py-3">
            <div class="flex items-center gap-4">
              <UIcon name="i-lucide-waypoints" class="size-4 shrink-0" :class="n.containers.length ? 'text-muted' : 'text-dimmed'" />
              <div class="min-w-0 flex-1">
                <p class="truncate font-medium">
                  {{ n.name }}
                  <span class="text-sm font-normal text-muted">· {{ n.driver }}</span>
                  <span v-if="n.internal" class="text-sm font-normal text-muted"> · internal</span>
                </p>
                <p class="truncate font-mono text-xs text-muted">
                  {{ n.subnets.join(', ') || '–' }}<template v-if="n.gateways.length"> · gw {{ n.gateways.join(', ') }}</template>
                </p>
              </div>
              <UBadge v-if="n.builtin" color="neutral" variant="subtle" size="sm" :label="t('docker.builtIn')" />
              <UBadge v-else-if="n.compose_project" color="neutral" variant="subtle" size="sm" :label="t('docker.compose', { name: n.compose_project })" />
              <template v-if="canManage && !['host', 'none'].includes(n.name)">
                <UTooltip :text="t('docker.networks.connect')">
                  <UButton class="nx-reveal" size="sm" color="neutral" variant="ghost" icon="i-lucide-plug" :aria-label="t('docker.networks.connect')" @click="connectTo = n" />
                </UTooltip>
                <UTooltip v-if="!n.builtin" :text="t('docker.remove')">
                  <UButton class="nx-reveal" size="sm" color="neutral" variant="ghost" icon="i-lucide-trash-2" :aria-label="t('docker.remove')" @click="removeTarget = n" />
                </UTooltip>
              </template>
            </div>
            <div v-if="n.containers.length" class="mt-2 flex flex-wrap gap-1.5 pl-8">
              <span v-for="c in n.containers" :key="c" class="inline-flex items-center gap-1 rounded-md bg-elevated px-2 py-0.5 text-xs text-muted">
                {{ c }}
                <button
                  v-if="canManage && !['host', 'none'].includes(n.name)"
                  type="button"
                  class="text-dimmed hover:text-error"
                  :aria-label="`${t('docker.networks.disconnect')} ${c}`"
                  :title="t('docker.networks.disconnect')"
                  @click="disconnect(n, c)"
                >
                  <UIcon name="i-lucide-x" class="size-3" />
                </button>
              </span>
            </div>
          </li>
        </ul>
      </div>

      <UModal v-model:open="createOpen" :title="t('docker.networks.new')">
        <template #body>
          <form id="new-network" class="grid gap-3 sm:grid-cols-2" @submit.prevent="create">
            <UFormField :label="t('docker.networks.name')" required>
              <UInput v-model="form.name" autofocus class="w-full font-mono" placeholder="media" />
            </UFormField>
            <UFormField :label="t('docker.networks.driver')">
              <USelect v-model="form.driver" :items="drivers" class="w-full" />
            </UFormField>
            <UFormField :label="t('docker.networks.subnet')" :hint="t('docker.networks.optional')">
              <UInput v-model="form.subnet" class="w-full font-mono" placeholder="172.30.0.0/24" />
            </UFormField>
            <UFormField :label="t('docker.networks.gateway')" :hint="t('docker.networks.optional')">
              <UInput v-model="form.gateway" class="w-full font-mono" placeholder="172.30.0.1" />
            </UFormField>
            <UFormField :label="t('docker.networks.ipRange')" :hint="t('docker.networks.optional')">
              <UInput v-model="form.ip_range" class="w-full font-mono" />
            </UFormField>
            <UFormField v-if="form.driver === 'macvlan' || form.driver === 'ipvlan'" :label="t('docker.networks.parent')" :help="t('docker.networks.parentHint')">
              <UInput v-model="form.parent" class="w-full font-mono" placeholder="eth0" />
            </UFormField>
            <div class="space-y-2 sm:col-span-2">
              <UCheckbox v-model="form.internal" :label="t('docker.networks.internal')" />
              <UCheckbox v-model="form.attachable" :label="t('docker.networks.attachable')" />
              <UCheckbox v-model="form.ipv6" :label="t('docker.networks.ipv6')" />
            </div>
          </form>
        </template>
        <template #footer>
          <div class="flex w-full justify-end gap-2">
            <UButton color="neutral" variant="ghost" :label="t('common.cancel')" @click="createOpen = false" />
            <UButton type="submit" form="new-network" :loading="busy" :disabled="!form.name.trim()" :label="t('docker.create')" />
          </div>
        </template>
      </UModal>

      <UModal :open="!!connectTo" :title="`${t('docker.networks.connect')}: ${connectTo?.name ?? ''}`" @update:open="(o) => !o && (connectTo = null)">
        <template #body>
          <form id="connect" class="space-y-3" @submit.prevent="connect">
            <UFormField :label="t('docker.networks.container')" required>
              <USelectMenu v-model="connectForm.container" :items="containerItems" class="w-full" />
            </UFormField>
            <UFormField :label="t('docker.networks.ip')" :hint="t('docker.networks.optional')">
              <UInput v-model="connectForm.ip" class="w-full font-mono" />
            </UFormField>
          </form>
        </template>
        <template #footer>
          <div class="flex w-full justify-end gap-2">
            <UButton color="neutral" variant="ghost" :label="t('common.cancel')" @click="connectTo = null" />
            <UButton type="submit" form="connect" :loading="busy" :disabled="!connectForm.container" :label="t('docker.networks.connect')" />
          </div>
        </template>
      </UModal>

      <UModal :open="!!removeTarget" :title="t('docker.removeNamed', { name: removeTarget?.name ?? '' })" @update:open="(o) => !o && (removeTarget = null)">
        <template #footer>
          <div class="flex w-full justify-end gap-2">
            <UButton color="neutral" variant="ghost" :label="t('common.cancel')" @click="removeTarget = null" />
            <UButton color="error" :loading="busy" :label="t('docker.remove')" @click="remove" />
          </div>
        </template>
      </UModal>
    </template>
  </UDashboardPanel>
</template>
