<script setup lang="ts">
import type { VolumeRow } from '~/composables/docker'

const route = useRoute()
const node = computed(() => String(route.params.node))
const { t } = useI18n()
const toast = useToast()
const canManage = useCanManage(node)

const vols = usePolling(() => api<VolumeRow[]>(nodePath(node.value, 'volumes')), 10000)
const q = ref('')
const filtered = computed(() => {
  const term = q.value.trim().toLowerCase()
  return (vols.data.value ?? []).filter((v) => !term || v.name.toLowerCase().includes(term) || (v.compose_project ?? '').includes(term))
})

const createOpen = ref(false)
const form = ref({ name: '', driver: 'local' })
const busy = ref(false)
async function create() {
  busy.value = true
  try {
    await api(nodePath(node.value, 'volumes'), { method: 'POST', body: form.value })
    createOpen.value = false
    form.value = { name: '', driver: 'local' }
    vols.refresh()
  } catch (e) {
    toast.add({ title: t('docker.job.failed'), description: apiError(e), color: 'error' })
  } finally {
    busy.value = false
  }
}

const removeTarget = ref<VolumeRow | null>(null)
const force = ref(false)
async function remove() {
  const v = removeTarget.value
  if (!v) return
  busy.value = true
  try {
    await api(nodePath(node.value, `volumes/${encodeURIComponent(v.name)}?force=${force.value}`), { method: 'DELETE' })
    toast.add({ title: t('docker.removed', { name: v.name }), color: 'success', icon: 'i-lucide-circle-check', duration: 2500 })
    removeTarget.value = null
    vols.refresh()
  } catch (e) {
    toast.add({ title: t('docker.job.failed'), description: apiError(e), color: 'error' })
  } finally {
    busy.value = false
  }
}

const pruneOpen = ref(false)
async function prune() {
  busy.value = true
  try {
    const r = await api<{ removed: number; reclaimed: number }>(nodePath(node.value, 'volumes/prune'), { method: 'POST', body: {} })
    toast.add({ title: r.removed ? t('docker.reclaimed', { size: formatBytes(r.reclaimed) }) : t('docker.nothingToClean'), color: 'success', icon: 'i-lucide-sparkles' })
    pruneOpen.value = false
    vols.refresh()
  } catch (e) {
    toast.add({ title: t('docker.job.failed'), description: apiError(e), color: 'error' })
  } finally {
    busy.value = false
  }
}
</script>

<template>
  <UDashboardPanel :id="`volumes-${node}`">
    <template #header>
      <NodeShell :node="node">
        <template #right>
          <template v-if="canManage">
            <UButton icon="i-lucide-sparkles" color="neutral" variant="ghost" :label="t('docker.volumes.prune')" class="hidden sm:inline-flex" @click="pruneOpen = true" />
            <UButton icon="i-lucide-plus" :label="t('docker.volumes.new')" @click="createOpen = true" />
          </template>
        </template>
      </NodeShell>
    </template>

    <template #body>
      <div class="mx-auto w-full max-w-7xl space-y-5">
        <UAlert v-if="!canManage" color="neutral" variant="subtle" icon="i-lucide-lock" :title="t('docker.manageOff')" />
        <UInput v-model="q" icon="i-lucide-search" :placeholder="t('docker.filter')" :aria-label="t('docker.filter')" class="w-full sm:w-72" />
        <UAlert v-if="vols.error.value" color="error" variant="subtle" icon="i-lucide-circle-alert" :title="vols.error.value" />
        <div v-else-if="vols.loading.value" class="space-y-2">
          <USkeleton v-for="i in 5" :key="i" class="h-14 rounded-lg" />
        </div>
        <div v-else-if="!filtered.length" class="rounded-xl border border-dashed border-default py-16 text-center">
          <UIcon name="i-lucide-hard-drive" class="size-6 text-dimmed" />
          <p class="mt-2 font-medium">{{ q ? t('docker.noMatch') : t('docker.volumes.empty') }}</p>
        </div>
        <ul v-else class="divide-y divide-default overflow-hidden rounded-xl border border-default">
          <li v-for="v in filtered" :key="v.name" class="group flex items-center gap-4 px-4 py-3">
            <UIcon name="i-lucide-hard-drive" class="size-4 shrink-0" :class="v.containers.length ? 'text-muted' : 'text-dimmed'" />
            <div class="min-w-0 flex-1">
              <p class="truncate font-mono text-[13px] font-medium">{{ v.name }}</p>
              <p class="truncate text-sm text-muted">
                {{ v.containers.length ? t('docker.inUseBy', { list: v.containers.join(', ') }) : t('docker.unused') }}
                <span v-if="v.driver !== 'local'"> · {{ v.driver }}</span>
                <span v-if="v.size != null"> · {{ formatBytes(v.size) }}</span>
                <span class="hidden font-mono text-xs text-dimmed lg:inline"> · {{ v.mountpoint }}</span>
              </p>
            </div>
            <UBadge v-if="v.compose_project" color="neutral" variant="subtle" size="sm" :label="t('docker.compose', { name: v.compose_project })" />
            <UTooltip v-if="canManage" :text="t('docker.remove')">
              <UButton class="nx-reveal" size="sm" color="neutral" variant="ghost" icon="i-lucide-trash-2" :aria-label="t('docker.remove')" @click="removeTarget = v; force = false" />
            </UTooltip>
          </li>
        </ul>
      </div>

      <UModal v-model:open="createOpen" :title="t('docker.volumes.new')">
        <template #body>
          <form id="new-volume" class="space-y-3" @submit.prevent="create">
            <UFormField :label="t('docker.volumes.name')" required>
              <UInput v-model="form.name" autofocus class="w-full font-mono" placeholder="media_data" />
            </UFormField>
            <UFormField :label="t('docker.volumes.driver')" :help="t('docker.volumes.driverHint')">
              <UInput v-model="form.driver" class="w-full font-mono" />
            </UFormField>
          </form>
        </template>
        <template #footer>
          <div class="flex w-full justify-end gap-2">
            <UButton color="neutral" variant="ghost" :label="t('common.cancel')" @click="createOpen = false" />
            <UButton type="submit" form="new-volume" :loading="busy" :disabled="!form.name.trim()" :label="t('docker.create')" />
          </div>
        </template>
      </UModal>

      <UModal :open="!!removeTarget" :title="t('docker.removeNamed', { name: removeTarget?.name ?? '' })" @update:open="(o) => !o && (removeTarget = null)">
        <template #body>
          <p class="text-sm text-muted">{{ t('docker.volumes.removeNote') }}</p>
          <UCheckbox v-if="removeTarget?.containers.length" v-model="force" class="mt-4" :label="t('docker.volumes.force')" />
        </template>
        <template #footer>
          <div class="flex w-full justify-end gap-2">
            <UButton color="neutral" variant="ghost" :label="t('common.cancel')" @click="removeTarget = null" />
            <UButton color="error" :loading="busy" :label="t('docker.remove')" @click="remove" />
          </div>
        </template>
      </UModal>

      <UModal v-model:open="pruneOpen" :title="t('docker.volumes.pruneTitle')">
        <template #body>
          <p class="text-sm text-muted">{{ t('docker.volumes.pruneNote') }}</p>
        </template>
        <template #footer>
          <div class="flex w-full justify-end gap-2">
            <UButton color="neutral" variant="ghost" :label="t('common.cancel')" @click="pruneOpen = false" />
            <UButton color="error" :loading="busy" :label="t('docker.volumes.prune')" @click="prune" />
          </div>
        </template>
      </UModal>
    </template>
  </UDashboardPanel>
</template>
