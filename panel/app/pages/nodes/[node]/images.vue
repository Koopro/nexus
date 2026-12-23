<script setup lang="ts">
import type { UpdateScope } from '~/utils/updatePreflight'
import type { DockerUsage, ImageRow, ImageScanResult, RegistryRow, UpdateStatus } from '~/composables/docker'

const route = useRoute()
const node = computed(() => String(route.params.node))
const { t } = useI18n()
const toast = useToast()
const canManage = useCanManage(node)
const runner = useJobRunner(node)

const images = usePolling(() => api<ImageRow[]>(nodePath(node.value, 'images')), 10000)
const updates = usePolling(() => api<UpdateStatus[]>(nodePath(node.value, 'images/updates')), 30000)
const usage = usePolling(() => api<DockerUsage>(nodePath(node.value, 'docker/usage')), 30000)
function refreshAll() {
  images.refresh()
  updates.refresh()
  usage.refresh()
}

const q = ref('')
const filtered = computed(() => {
  const term = q.value.trim().toLowerCase()
  return (images.data.value ?? []).filter((i) => !term || i.tags.some((x) => x.toLowerCase().includes(term)) || i.id.includes(term))
})
const updateFor = computed(() => {
  const m = new Map<string, UpdateStatus>()
  for (const u of updates.data.value ?? []) m.set(u.image, u)
  return m
})
const available = computed(() => (updates.data.value ?? []).filter((u) => u.update))
function statusOf(img: ImageRow) {
  for (const tag of img.tags) {
    const u = updateFor.value.get(tag)
    if (u) return u
  }
  return null
}

// Security check, only when asked
const scans = ref<{ scans: Record<string, ImageScanResult>; job: string | null; ready: boolean } | null>(null)
async function loadScans() {
  scans.value = await api<NonNullable<typeof scans.value>>(nodePath(node.value, 'images/scans')).catch(() => null)
}
onMounted(loadScans)
const imageName = (i: ImageRow) => i.tags[0] ?? i.id.replace('sha256:', '').slice(0, 12)
const scanTarget = ref<ImageRow | null>(null)
const scanShown = ref<ImageRow | null>(null)
function askScan(img: ImageRow) {
  scanShown.value = null
  // The first one downloads the scanner and its list, so that is said before.
  if (scans.value?.ready) runScan(img)
  else scanTarget.value = img
}
function runScan(img: ImageRow) {
  scanTarget.value = null
  runner.start('images/scan', { id: img.id }, async (j) => {
    await loadScans()
    if (j.state === 'ok' && scans.value?.scans[img.id]) {
      runner.open.value = false
      scanShown.value = img
    }
  })
}
function scanBadge(s: ImageScanResult) {
  const bad = (s.counts.critical ?? 0) + (s.counts.high ?? 0)
  if (s.outdated) return { color: 'error' as const, label: t('scan.outdatedShort') }
  if (bad) return { color: s.counts.critical ? ('error' as const) : ('warning' as const), label: t('scan.serious', bad) }
  return { color: 'neutral' as const, label: t('scan.noSerious') }
}

// Pull
const pullName = ref('')
const discoveryOpen = ref(false)
const discoveryMounted = ref(false)
function showDiscovery() {
  discoveryMounted.value = true
  discoveryOpen.value = true
}
function pull() {
  const image = pullName.value.trim()
  if (!image) return
  runner.start('images/pull', { image }, () => {
    pullName.value = ''
    refreshAll()
  })
}

function checkUpdates() {
  runner.start('images/updates', { force: true }, () => refreshAll())
}
const updateScope = shallowRef<UpdateScope | null>(null)
const { can } = useMe()
const canUpdate = computed(() => canManage.value && can('operator'))
function runUpdate() {
  const scope = updateScope.value
  updateScope.value = null
  if (canUpdate.value && scope?.kind === 'images') updateReviewed(scope.refs)
}
async function updateReviewed(refs: string[]) {
  for (const image of refs) {
    const id = await runner.start('images/update', { image }, () => refreshAll())
    if (!id || refs.length === 1) break
    await new Promise<void>((resolve) => {
      const stop = watch(runner.open, (o) => {
        if (!o) {
          stop()
          resolve()
        }
      })
    })
  }
}

// Remove
const removeTarget = ref<ImageRow | null>(null)
const removeForce = ref(false)
const removing = ref(false)
async function remove() {
  const img = removeTarget.value
  if (!img) return
  removing.value = true
  try {
    await api(nodePath(node.value, `images/${encodeURIComponent(img.id)}?force=${removeForce.value}`), { method: 'DELETE' })
    toast.add({ title: t('docker.removed', { name: img.tags[0] ?? img.id.slice(7, 19) }), color: 'success', icon: 'i-lucide-circle-check', duration: 2500 })
    removeTarget.value = null
    refreshAll()
  } catch (e) {
    toast.add({ title: t('docker.job.failed'), description: apiError(e), color: 'error' })
  } finally {
    removing.value = false
  }
}

// Clean up
const cleanOpen = ref(false)
const clean = ref({ containers: true, images: true, all_images: false, networks: true, volumes: false, build_cache: true })
const cleaning = ref(false)
async function runClean() {
  cleaning.value = true
  try {
    const r = await api<{ reclaimed: number }>(nodePath(node.value, 'docker/prune'), { method: 'POST', body: clean.value })
    toast.add({ title: r.reclaimed ? t('docker.reclaimed', { size: formatBytes(r.reclaimed) }) : t('docker.nothingToClean'), color: 'success', icon: 'i-lucide-sparkles' })
    cleanOpen.value = false
    refreshAll()
  } catch (e) {
    toast.add({ title: t('docker.job.failed'), description: apiError(e), color: 'error' })
  } finally {
    cleaning.value = false
  }
}
const reclaimable = computed(() => {
  const u = usage.data.value
  return u ? u.images.reclaimable + u.containers.reclaimable + u.build_cache.reclaimable : 0
})

// Registries
const regOpen = ref(false)
const registries = ref<RegistryRow[]>([])
const regForm = ref({ server: '', username: '', password: '' })
const regBusy = ref(false)
async function loadRegistries() {
  registries.value = await api<RegistryRow[]>(nodePath(node.value, 'registries')).catch(() => [])
}
watch(regOpen, (o) => o && loadRegistries())
async function addRegistry() {
  regBusy.value = true
  try {
    await api(nodePath(node.value, 'registries'), { method: 'POST', body: regForm.value })
    regForm.value = { server: '', username: '', password: '' }
    await loadRegistries()
  } catch (e) {
    toast.add({ title: t('docker.job.failed'), description: apiError(e), color: 'error' })
  } finally {
    regBusy.value = false
  }
}
async function removeRegistry(r: RegistryRow) {
  try {
    await api(nodePath(node.value, `registries/${r.id}`), { method: 'DELETE' })
    await loadRegistries()
  } catch (e) {
    toast.add({ title: t('docker.job.failed'), description: apiError(e), color: 'error' })
  }
}
</script>

<template>
  <UDashboardPanel :id="`images-${node}`">
    <template #header>
      <NodeShell :node="node">
        <template #right>
          <UButton icon="i-lucide-key-round" color="neutral" variant="ghost" :label="t('docker.images.registries')" @click="regOpen = true" />
        </template>
      </NodeShell>
    </template>

    <template #body>
      <div class="mx-auto w-full max-w-7xl space-y-5">
        <UAlert v-if="!canManage" color="neutral" variant="subtle" icon="i-lucide-lock" :title="t('docker.manageOff')" />

        <!-- Disk usage -->
        <div v-if="usage.data.value" class="flex flex-wrap items-center gap-x-8 gap-y-3 rounded-xl border border-default px-4 py-3">
          <div v-for="k in (['images', 'containers', 'volumes', 'build_cache'] as const)" :key="k">
            <p class="text-xs text-muted">{{ t(`docker.usage.${k === 'build_cache' ? 'buildCache' : k}`) }}</p>
            <p class="num font-medium">{{ formatBytes(usage.data.value[k].size) }}</p>
          </div>
          <div class="ml-auto flex items-center gap-3">
            <span v-if="reclaimable > 0" class="text-sm text-muted">{{ t('docker.usage.reclaimable', { size: formatBytes(reclaimable) }) }}</span>
            <UButton v-if="canManage" icon="i-lucide-sparkles" color="neutral" variant="outline" :label="t('docker.cleanUp')" @click="cleanOpen = true" />
          </div>
        </div>

        <div class="flex flex-wrap items-center gap-3">
          <UInput v-model="q" icon="i-lucide-search" :placeholder="t('docker.filter')" :aria-label="t('docker.filter')" class="w-full sm:w-64" />
          <form v-if="canManage" class="flex gap-2" @submit.prevent="pull">
            <UInput v-model="pullName" icon="i-lucide-download" :placeholder="t('docker.images.pullPlaceholder')" :aria-label="t('docker.images.pull')" class="w-56 font-mono" />
            <UButton type="submit" color="neutral" variant="outline" :label="t('docker.images.pull')" :disabled="!pullName.trim()" />
          </form>
          <UButton v-if="canUpdate" icon="i-lucide-search" color="neutral" variant="outline" :label="t('composeBuilder.discovery.open')" @click="showDiscovery" />
          <div class="ml-auto flex items-center gap-2">
            <span v-if="updates.data.value?.length" class="text-sm" :class="available.length ? 'font-medium text-warning' : 'text-muted'">
              {{ available.length ? t('docker.images.updatesFound', available.length) : t('docker.images.upToDate') }}
            </span>
            <UButton v-if="available.length > 1 && canUpdate" icon="i-lucide-arrow-up-circle" :label="t('docker.images.updateAll')" @click="updateScope = { kind: 'images', refs: available.map(u => u.image) }" />
            <UButton icon="i-lucide-refresh-cw" color="neutral" variant="outline" :label="t('docker.images.checkUpdates')" @click="checkUpdates" />
          </div>
        </div>

        <UAlert v-if="images.error.value" color="error" variant="subtle" icon="i-lucide-circle-alert" :title="images.error.value" />
        <div v-else-if="images.loading.value" class="space-y-2">
          <USkeleton v-for="i in 6" :key="i" class="h-14 rounded-lg" />
        </div>
        <div v-else-if="!filtered.length" class="rounded-xl border border-dashed border-default py-16 text-center">
          <UIcon name="i-lucide-disc-3" class="size-6 text-dimmed" />
          <p class="mt-2 font-medium">{{ q ? t('docker.noMatch') : t('docker.images.empty') }}</p>
        </div>
        <ul v-else class="divide-y divide-default overflow-hidden rounded-xl border border-default">
          <li v-for="img in filtered" :key="img.id" class="group flex items-center gap-4 px-4 py-3">
            <div class="min-w-0 flex-1">
              <p class="truncate font-mono text-[13px] font-medium">
                <template v-if="img.tags[0]">{{ img.tags[0] }}</template>
                <span v-else class="font-sans font-normal text-muted italic">{{ t('docker.images.dangling') }}</span>
                <span v-if="img.tags.length > 1" class="font-sans text-xs font-normal text-dimmed">+{{ img.tags.length - 1 }}</span>
              </p>
              <p class="truncate text-sm text-muted">
                <span class="font-mono text-xs">{{ img.id.replace('sha256:', '').slice(0, 12) }}</span>
                · {{ formatBytes(img.size) }}
                · {{ img.containers.length ? t('docker.inUseBy', { list: img.containers.join(', ') }) : t('docker.unused') }}
              </p>
            </div>
            <UButton
              v-if="scans?.scans[img.id]"
              size="sm"
              variant="subtle"
              icon="i-lucide-shield"
              :color="scanBadge(scans.scans[img.id]!).color"
              :label="scanBadge(scans.scans[img.id]!).label"
              :ui="{ label: 'max-sm:hidden' }"
              :aria-label="scanBadge(scans.scans[img.id]!).label"
              @click="scanShown = img"
            />
            <UTooltip v-else-if="scans && canUpdate" :text="t('scan.check')">
              <UButton class="nx-reveal" size="sm" color="neutral" variant="ghost" icon="i-lucide-shield" :aria-label="t('scan.check')" @click="askScan(img)" />
            </UTooltip>
            <template v-if="statusOf(img)">
              <UTooltip v-if="statusOf(img)!.error" :text="t('docker.images.cantCheck', { reason: statusOf(img)!.error })">
                <UIcon name="i-lucide-circle-help" class="size-4 text-dimmed" />
              </UTooltip>
              <UButton
                v-else-if="statusOf(img)!.update && canUpdate"
                size="sm"
                color="warning"
                variant="subtle"
                icon="i-lucide-arrow-up-circle"
                :label="t('docker.images.update')"
                @click="updateScope = { kind: 'images', refs: [statusOf(img)!.image] }"
              />
            </template>
            <UTooltip v-if="canManage" :text="t('docker.remove')">
              <UButton class="nx-reveal" size="sm" color="neutral" variant="ghost" icon="i-lucide-trash-2" :aria-label="t('docker.remove')" @click="removeTarget = img; removeForce = false" />
            </UTooltip>
          </li>
        </ul>
      </div>

      <LazyHubImagePicker v-if="canUpdate && discoveryMounted" v-model:open="discoveryOpen" :node="node" @choose="v => pullName = v" />
      <JobModal v-model:open="runner.open.value" :node="node" :job="runner.job.value" @finished="runner.finished" />

      <UpdatePreflight :node="node" :scope="updateScope" :enabled="canUpdate" @close="updateScope = null" @confirm="runUpdate" />

      <LazyImageScan v-if="scanShown && scans?.scans[scanShown.id]" :open="true" :name="imageName(scanShown)" :scan="scans.scans[scanShown.id]!" :can-scan="canUpdate" @update:open="(o) => o || (scanShown = null)" @again="askScan(scanShown)" />
      <UModal :open="!!scanTarget" :title="t('scan.firstTitle')" @update:open="(o) => o || (scanTarget = null)">
        <template #body>
          <p class="text-sm">{{ t('scan.first') }}</p>
          <p class="mt-2 text-sm text-muted">{{ t('scan.firstPrivacy') }}</p>
        </template>
        <template #footer>
          <div class="flex w-full justify-end gap-2">
            <UButton color="neutral" variant="ghost" :label="t('common.cancel')" @click="scanTarget = null" />
            <UButton icon="i-lucide-shield" :label="t('scan.start')" @click="scanTarget && runScan(scanTarget)" />
          </div>
        </template>
      </UModal>

      <UModal :open="!!removeTarget" :title="t('docker.images.removeImageTitle', { name: removeTarget?.tags[0] ?? removeTarget?.id.slice(7, 19) ?? '' })" @update:open="(o) => !o && (removeTarget = null)">
        <template #body>
          <UCheckbox v-model="removeForce" :label="t('docker.images.force')" />
        </template>
        <template #footer>
          <div class="flex w-full justify-end gap-2">
            <UButton color="neutral" variant="ghost" :label="t('common.cancel')" @click="removeTarget = null" />
            <UButton color="error" :loading="removing" :label="t('docker.remove')" @click="remove" />
          </div>
        </template>
      </UModal>

      <UModal v-model:open="cleanOpen" :title="t('docker.usage.cleanTitle')">
        <template #body>
          <p class="mb-4 text-sm text-muted">{{ t('docker.usage.cleanNote') }}</p>
          <div class="space-y-2.5">
            <UCheckbox v-model="clean.containers" :label="t('docker.usage.stoppedContainers')" />
            <UCheckbox v-model="clean.images" :label="t('docker.usage.danglingImages')" />
            <UCheckbox v-model="clean.all_images" :label="t('docker.usage.unusedImages')" />
            <UCheckbox v-model="clean.networks" :label="t('docker.usage.unusedNetworks')" />
            <UCheckbox v-model="clean.build_cache" :label="t('docker.usage.buildCacheOpt')" />
            <UCheckbox v-model="clean.volumes" color="error" :label="t('docker.usage.unusedVolumes')" />
          </div>
        </template>
        <template #footer>
          <div class="flex w-full justify-end gap-2">
            <UButton color="neutral" variant="ghost" :label="t('common.cancel')" @click="cleanOpen = false" />
            <UButton :color="clean.volumes ? 'error' : 'primary'" icon="i-lucide-sparkles" :loading="cleaning" :label="t('docker.usage.run')" @click="runClean" />
          </div>
        </template>
      </UModal>

      <USlideover v-model:open="regOpen" :title="t('docker.images.registries')" :description="t('docker.images.registriesHint')">
        <template #body>
          <ul v-if="registries.length" class="mb-6 divide-y divide-default rounded-lg border border-default">
            <li v-for="r in registries" :key="r.id" class="flex items-center gap-3 px-3 py-2.5">
              <UIcon name="i-lucide-key-round" class="size-4 text-muted" />
              <div class="min-w-0 flex-1">
                <p class="truncate font-medium">{{ r.server }}</p>
                <p class="truncate text-sm text-muted">{{ r.username }}</p>
              </div>
              <UButton v-if="canManage" size="sm" color="neutral" variant="ghost" icon="i-lucide-trash-2" :aria-label="t('docker.remove')" @click="removeRegistry(r)" />
            </li>
          </ul>
          <p v-else class="mb-6 text-sm text-muted">{{ t('docker.images.noRegistries') }}</p>
          <form v-if="canManage" class="space-y-3" @submit.prevent="addRegistry">
            <UFormField :label="t('docker.images.server')">
              <UInput v-model="regForm.server" :placeholder="t('docker.images.serverPlaceholder')" class="w-full" />
            </UFormField>
            <UFormField :label="t('docker.images.username')">
              <UInput v-model="regForm.username" autocomplete="off" class="w-full" />
            </UFormField>
            <UFormField :label="t('docker.images.password')">
              <UInput v-model="regForm.password" type="password" autocomplete="new-password" class="w-full" />
            </UFormField>
            <UButton type="submit" icon="i-lucide-plus" :loading="regBusy" :disabled="!regForm.server || !regForm.username || !regForm.password" :label="t('docker.images.addRegistry')" />
          </form>
        </template>
      </USlideover>
    </template>
  </UDashboardPanel>
</template>
