<script setup lang="ts">
import type { HaBackup, HaEntity, HaOverview, HaUpdate } from '~/composables/homeassistant'

const { t } = useI18n()
const route = useRoute()
const router = useRouter()
const toast = useToast()
const node = computed(() => String(route.params.node))
const id = computed(() => String(route.params.id))
const { nodes } = useNodes()
const entry = computed(() => nodes.value.find((n) => n.id === node.value))

const overview = usePolling(() => api<HaOverview>(nodePath(node.value, 'homeassistant')), 10000)
const ha = computed(() => overview.data.value?.instances.find((i) => i.id === id.value) ?? null)
const link = computed(() => (ha.value ? haLink(ha.value, entry.value) : null))
const title = computed(() => ha.value?.location_name || ha.value?.name || 'Home Assistant')

const tabs = computed(() => [
  { label: t('homeassistant.tabs.updates'), value: 'updates', icon: 'i-lucide-arrow-up-circle' },
  { label: t('homeassistant.tabs.backups'), value: 'backups', icon: 'i-lucide-archive' },
  { label: t('homeassistant.tabs.logs'), value: 'logs', icon: 'i-lucide-scroll-text' },
  { label: t('homeassistant.tabs.entities'), value: 'entities', icon: 'i-lucide-toggle-right' },
  { label: t('homeassistant.tabs.settings'), value: 'settings', icon: 'i-lucide-settings' },
])
const tab = computed({
  get: () => (typeof route.query.tab === 'string' ? route.query.tab : 'updates'),
  set: (v) => router.replace({ query: { ...route.query, tab: v } }),
})

// --- Restart
const restarting = ref(false)
async function restart(container = false) {
  if (restarting.value) return
  restarting.value = true
  try {
    await api(haPath(node.value, id.value, 'restart'), { method: 'POST', body: { container } })
    toast.add({ title: t('homeassistant.restart.done'), color: 'success', icon: 'i-lucide-rotate-cw', duration: 3000 })
    setTimeout(() => overview.refresh(), 3000)
  } catch (e) {
    toast.add({ title: t('homeassistant.restart.failed'), description: apiError(e), color: 'error' })
  } finally {
    restarting.value = false
  }
}
const restartMenu = computed(() =>
  ha.value?.container && ha.value.has_token
    ? [[{ label: t('homeassistant.restart.container'), description: t('homeassistant.restart.containerHint'), icon: 'i-lucide-container', onSelect: () => restart(true) }]]
    : [],
)

// --- Updates
const withBackup = ref<Record<string, boolean>>({})
const installing = ref<Record<string, boolean>>({})
async function install(u: HaUpdate) {
  installing.value = { ...installing.value, [u.entity_id]: true }
  try {
    await api(haPath(node.value, id.value, 'update'), {
      method: 'POST',
      body: { entity_id: u.entity_id, backup: u.backup && (withBackup.value[u.entity_id] ?? true) },
    })
    toast.add({ title: t('homeassistant.updates.started', { name: u.title }), color: 'success', icon: 'i-lucide-circle-check', duration: 3000 })
    setTimeout(() => overview.refresh(), 2000)
  } catch (e) {
    toast.add({ title: t('homeassistant.updates.failed'), description: apiError(e), color: 'error' })
  } finally {
    installing.value = { ...installing.value, [u.entity_id]: false }
  }
}
// A Container install has no update entity for Home Assistant itself; say how to update it.
const containerUpdate = computed(
  () =>
    !!ha.value?.update_available &&
    !ha.value.updates.some((u) => u.entity_id === 'update.home_assistant_core_update') &&
    ha.value.source !== 'supervised',
)

// --- Backups
interface BackupInfo {
  backups: HaBackup[]
  last_completed_automatic: string | null
  next_automatic: string | null
  running: boolean
}
const backups = ref<BackupInfo | null>(null)
const backupsError = ref<string | null>(null)
const backingUp = ref(false)
async function loadBackups() {
  try {
    backups.value = await api<BackupInfo>(haPath(node.value, id.value, 'backups'))
    backupsError.value = null
  } catch (e) {
    backupsError.value = apiError(e)
  }
}
async function createBackup() {
  backingUp.value = true
  try {
    await api(haPath(node.value, id.value, 'backups'), { method: 'POST' })
    toast.add({ title: t('homeassistant.backups.started'), color: 'success', icon: 'i-lucide-archive', duration: 4000 })
    setTimeout(loadBackups, 4000)
  } catch (e) {
    toast.add({ title: t('homeassistant.backups.failed'), description: apiError(e), color: 'error' })
  } finally {
    backingUp.value = false
  }
}
const dateTime = (iso: string | null) => (iso ? new Date(iso).toLocaleString(intlLocale(), { dateStyle: 'medium', timeStyle: 'short' }) : '')

// --- Logs
const logLines = ref(300)
const logs = ref<{ source: string; text: string } | null>(null)
const logsError = ref<string | null>(null)
const logsLoading = ref(false)
const logBox = useTemplateRef<HTMLElement>('logBox')
async function loadLogs() {
  logsLoading.value = true
  try {
    logs.value = await api(haPath(node.value, id.value, `logs?lines=${logLines.value}`))
    logsError.value = null
    await nextTick()
    logBox.value?.scrollTo({ top: logBox.value.scrollHeight })
  } catch (e) {
    logsError.value = apiError(e)
  } finally {
    logsLoading.value = false
  }
}
function logClass(line: string) {
  if (/\b(ERROR|CRITICAL)\b/.test(line)) return 'text-error'
  if (/\bWARNING\b/.test(line)) return 'text-warning'
  return ''
}

// --- Entities
const entities = ref<HaEntity[] | null>(null)
const entitiesError = ref<string | null>(null)
const q = ref('')
const domain = ref('all')
const switching = ref<Record<string, boolean>>({})
async function loadEntities() {
  try {
    entities.value = await api<HaEntity[]>(haPath(node.value, id.value, 'entities'))
    entitiesError.value = null
  } catch (e) {
    entitiesError.value = apiError(e)
  }
}
const domainItems = computed(() => [
  { label: t('homeassistant.entitiesTab.all'), value: 'all' },
  ...[...new Set((entities.value ?? []).map((e) => e.domain))].map((d) => ({ label: d, value: d })),
])
const shownEntities = computed(() => {
  const term = q.value.trim().toLowerCase()
  return (entities.value ?? [])
    .filter((e) => domain.value === 'all' || e.domain === domain.value)
    .filter((e) => !term || e.name.toLowerCase().includes(term) || e.entity_id.includes(term))
})
async function toggle(e: HaEntity) {
  switching.value = { ...switching.value, [e.entity_id]: true }
  const before = e.state
  e.state = before === 'on' ? 'off' : 'on'
  try {
    await api(haPath(node.value, id.value, `entities/${e.entity_id}/toggle`), { method: 'POST' })
  } catch (err) {
    e.state = before
    toast.add({ title: t('homeassistant.entitiesTab.toggleFailed', { name: e.name }), description: apiError(err), color: 'error' })
  } finally {
    switching.value = { ...switching.value, [e.entity_id]: false }
  }
}

// --- Settings
const confirmRemove = ref(false)
async function remove() {
  try {
    await api(haPath(node.value, id.value), { method: 'DELETE' })
    toast.add({ title: t('homeassistant.form.removed'), color: 'success', duration: 2500 })
    await navigateTo('/homeassistant')
  } catch (e) {
    toast.add({ title: t('homeassistant.form.failed'), description: apiError(e), color: 'error' })
  }
}
async function saved(newId: string) {
  await overview.refresh()
  if (newId && newId !== id.value) await navigateTo(`/homeassistant/${node.value}/${newId}?tab=settings`)
  else tab.value = 'updates'
}

// Load a tab's data when it opens, and when a token appears.
watch(
  [tab, () => ha.value?.has_token],
  ([v, hasToken]) => {
    if (v === 'logs' && (hasToken || ha.value?.container)) loadLogs()
    if (!hasToken) return
    if (v === 'backups') loadBackups()
    if (v === 'entities') loadEntities()
  },
  { immediate: true },
)
watch(logLines, loadLogs)
</script>

<template>
  <UDashboardPanel :id="`ha-${node}-${id}`">
    <template #header>
      <UDashboardNavbar :ui="{ title: 'gap-2.5' }">
        <template #leading><UDashboardSidebarCollapse /></template>
        <template #title>
          <!-- Phones: a back arrow instead of the full trail, so the name has room. -->
          <UButton to="/homeassistant" icon="i-lucide-arrow-left" color="neutral" variant="ghost" size="sm" class="-ml-1.5 sm:hidden" :aria-label="t('homeassistant.title')" />
          <NuxtLink to="/homeassistant" class="font-normal text-muted hover:text-default max-sm:hidden">{{ t('homeassistant.title') }}</NuxtLink>
          <UIcon name="i-lucide-chevron-right" class="size-4 text-dimmed max-sm:hidden" />
          <StatusDot v-if="ha" :status="haDot(ha)" :label="t(`homeassistant.status.${ha.status}`)" />
          <span class="truncate">{{ title }}</span>
        </template>
        <template #right>
          <template v-if="ha">
            <UButton v-if="link" icon="i-lucide-external-link" :label="t('homeassistant.open')" color="neutral" variant="outline" :to="link" target="_blank" />
            <UFieldGroup v-if="ha.has_token || ha.container">
              <UButton icon="i-lucide-rotate-cw" :label="t('homeassistant.restart.label')" color="neutral" variant="outline" :loading="restarting" @click="restart(false)" />
              <UDropdownMenu v-if="restartMenu.length" :items="restartMenu">
                <UButton icon="i-lucide-chevron-down" color="neutral" variant="outline" :aria-label="t('homeassistant.restart.container')" />
              </UDropdownMenu>
            </UFieldGroup>
          </template>
        </template>
      </UDashboardNavbar>
      <UDashboardToolbar class="py-0">
        <UTabs v-model="tab" :items="tabs" :content="false" variant="link" color="neutral" class="-mb-px" :ui="{ trigger: 'py-3' }" />
      </UDashboardToolbar>
    </template>

    <template #body>
      <div class="mx-auto flex h-full w-full max-w-5xl flex-col gap-5">
        <UAlert v-if="overview.error.value" color="error" variant="subtle" icon="i-lucide-circle-alert" :title="overview.error.value" />
        <USkeleton v-if="overview.loading.value" class="h-24 rounded-xl" />

        <template v-if="ha">
          <dl class="flex flex-wrap gap-x-10 gap-y-3 text-sm [&_dd]:mt-0.5 [&_dt]:text-xs [&_dt]:text-muted">
            <div>
              <dt>{{ t('homeassistant.version') }}</dt>
              <dd class="num font-medium">{{ ha.version ?? '–' }}</dd>
            </div>
            <div v-if="ha.latest_version">
              <dt>{{ t('homeassistant.latest') }}</dt>
              <dd class="num font-medium" :class="ha.update_available ? 'text-warning' : ''">{{ ha.latest_version }}</dd>
            </div>
            <div v-if="ha.install_type">
              <dt>{{ t('homeassistant.installType') }}</dt>
              <dd class="font-medium">{{ t(`homeassistant.installTypes.${ha.install_type}`) }}</dd>
            </div>
            <div v-if="ha.entity_count != null">
              <dt>{{ t('homeassistant.entities') }}</dt>
              <dd class="num font-medium">{{ formatNumber(ha.entity_count) }}</dd>
            </div>
            <div v-if="ha.container">
              <dt>Container</dt>
              <dd class="font-medium">
                <NuxtLink :to="`/nodes/${node}/containers/${ha.container.id}`" class="hover:text-primary">{{ ha.container.name }}</NuxtLink>
              </dd>
            </div>
            <div v-if="entry && nodes.length > 1">
              <dt>{{ t('nav.machines') }}</dt>
              <dd class="font-medium">{{ entry.name }}</dd>
            </div>
          </dl>

          <UAlert v-if="ha.error" color="error" variant="subtle" icon="i-lucide-circle-alert" :title="ha.error" />
          <UAlert
            v-if="!ha.has_token && tab !== 'settings'"
            color="neutral"
            variant="subtle"
            icon="i-lucide-key-round"
            :title="t('homeassistant.noToken')"
            :actions="[{ label: t('homeassistant.addToken'), color: 'neutral', variant: 'outline', onClick: () => { tab = 'settings' } }]"
          />

          <!-- Updates -->
          <section v-if="tab === 'updates'" class="space-y-3">
            <UAlert
              v-if="containerUpdate"
              color="warning"
              variant="subtle"
              icon="i-lucide-arrow-up-circle"
              :title="t('homeassistant.updates.newer', { latest: ha.latest_version, installed: ha.version })"
              :description="t('homeassistant.updates.containerHint')"
            />
            <ul v-if="ha.updates.length" class="divide-y divide-default rounded-xl border border-default">
              <li v-for="u in ha.updates" :key="u.entity_id" class="flex flex-wrap items-center gap-3 px-4 py-3">
                <div class="min-w-0 flex-1 basis-48">
                  <p class="truncate font-medium">{{ u.title }}</p>
                  <p class="num text-sm whitespace-nowrap text-muted">{{ u.installed }} → <span class="text-default">{{ u.latest }}</span></p>
                </div>
                <UButton v-if="u.release_url" size="sm" color="neutral" variant="ghost" icon="i-lucide-file-text" :label="t('homeassistant.updates.notes')" :to="u.release_url" target="_blank" />
                <UCheckbox
                  v-if="u.backup"
                  :model-value="withBackup[u.entity_id] ?? true"
                  :label="t('homeassistant.updates.withBackup')"
                  @update:model-value="(v) => (withBackup = { ...withBackup, [u.entity_id]: !!v })"
                />
                <UButton
                  size="sm"
                  :loading="installing[u.entity_id] || u.in_progress"
                  :label="u.in_progress ? t('homeassistant.updates.installing') : t('homeassistant.updates.install')"
                  @click="install(u)"
                />
              </li>
            </ul>
            <p v-else-if="ha.has_token && ha.status === 'online' && !containerUpdate" class="flex items-center gap-2 text-sm text-muted">
              <UIcon name="i-lucide-circle-check" class="size-4 text-success" /> {{ t('homeassistant.updates.none') }}
            </p>
          </section>

          <!-- Backups -->
          <section v-if="tab === 'backups' && ha.has_token" class="space-y-3">
            <div class="flex flex-wrap items-center gap-3">
              <UButton icon="i-lucide-archive" :label="backingUp ? t('homeassistant.backups.creating') : t('homeassistant.backups.create')" :loading="backingUp" @click="createBackup" />
              <p v-if="backups" class="text-sm text-muted">
                <template v-if="backups.last_completed_automatic || backups.next_automatic">
                  <template v-if="backups.last_completed_automatic">{{ t('homeassistant.backups.lastAuto', { when: dateTime(backups.last_completed_automatic) }) }}</template>
                  <template v-if="backups.next_automatic">{{ backups.last_completed_automatic ? ', ' : '' }}{{ t('homeassistant.backups.nextAuto', { when: dateTime(backups.next_automatic) }) }}</template>
                </template>
                <template v-else>{{ t('homeassistant.backups.noAuto') }}</template>
              </p>
            </div>
            <UAlert v-if="backups?.running" color="info" variant="subtle" icon="i-lucide-loader" :title="t('homeassistant.backups.running')" />
            <UAlert v-if="backupsError" color="error" variant="subtle" icon="i-lucide-circle-alert" :title="backupsError" />
            <USkeleton v-else-if="!backups" class="h-24 rounded-xl" />
            <p v-else-if="!backups.backups.length" class="text-sm text-muted">{{ t('homeassistant.backups.none') }}</p>
            <ul v-else class="divide-y divide-default rounded-xl border border-default">
              <li v-for="b in backups.backups" :key="b.id" class="flex flex-wrap items-center gap-3 px-4 py-3">
                <UIcon name="i-lucide-archive" class="size-4 text-muted" />
                <div class="min-w-0 flex-1">
                  <p class="truncate font-medium">{{ b.name }}</p>
                  <p class="text-sm text-muted">{{ dateTime(b.date) }} · <span class="font-mono text-xs">{{ b.locations.join(', ') }}</span></p>
                </div>
                <UBadge v-if="b.automatic" color="neutral" variant="subtle" size="sm" :label="t('homeassistant.backups.automatic')" />
                <UBadge v-if="b.protected" color="neutral" variant="subtle" size="sm" icon="i-lucide-lock" :label="t('homeassistant.backups.protected')" />
                <span class="num text-sm text-muted">{{ formatBytes(b.size_bytes) }}</span>
              </li>
            </ul>
          </section>

          <!-- Logs -->
          <section v-if="tab === 'logs' && (ha.has_token || ha.container)" class="flex min-h-0 flex-1 flex-col gap-3">
            <div class="flex flex-wrap items-center gap-3">
              <USelect v-model="logLines" :items="[100, 300, 1000, 3000]" class="w-28" :aria-label="t('homeassistant.logs.lines')" />
              <UButton icon="i-lucide-refresh-cw" :label="t('homeassistant.logs.refresh')" color="neutral" variant="outline" :loading="logsLoading" @click="loadLogs" />
              <span v-if="logs" class="text-sm text-muted">{{ t(`homeassistant.logs.source.${logs.source}`) }}</span>
            </div>
            <UAlert v-if="logsError" color="error" variant="subtle" icon="i-lucide-circle-alert" :title="logsError" />
            <div ref="logBox" class="min-h-80 flex-1 overflow-auto rounded-xl border border-default bg-elevated/40 p-3 font-mono text-xs leading-relaxed">
              <p v-if="logs && !logs.text.trim()" class="text-muted">{{ t('homeassistant.logs.empty') }}</p>
              <div v-for="(line, n) in logs?.text.split('\n') ?? []" :key="n" class="whitespace-pre-wrap break-all" :class="logClass(line)">{{ line }}</div>
            </div>
          </section>

          <!-- Entities -->
          <section v-if="tab === 'entities' && ha.has_token" class="space-y-3">
            <div class="flex flex-wrap items-center gap-3">
              <UInput v-model="q" icon="i-lucide-search" :placeholder="t('homeassistant.entitiesTab.filter')" class="w-full sm:w-72" />
              <USelect v-model="domain" :items="domainItems" class="w-48" />
              <span v-if="entities" class="num text-sm text-muted">{{ t('homeassistant.entitiesTab.count', { shown: shownEntities.length, total: entities.length }) }}</span>
            </div>
            <UAlert v-if="entitiesError" color="error" variant="subtle" icon="i-lucide-circle-alert" :title="entitiesError" />
            <USkeleton v-else-if="!entities" class="h-40 rounded-xl" />
            <p v-else-if="!shownEntities.length" class="text-sm text-muted">{{ t('homeassistant.entitiesTab.none') }}</p>
            <ul v-else class="divide-y divide-default rounded-xl border border-default">
              <li v-for="e in shownEntities.slice(0, 500)" :key="e.entity_id" class="flex items-center gap-3 px-4 py-2.5">
                <div class="min-w-0 flex-1">
                  <p class="truncate text-sm font-medium">{{ e.name }}</p>
                  <p class="truncate font-mono text-xs text-muted">{{ e.entity_id }}</p>
                </div>
                <USwitch v-if="e.toggle" :model-value="e.state === 'on'" :loading="switching[e.entity_id]" :aria-label="e.name" @update:model-value="toggle(e)" />
                <span v-else class="num max-w-48 truncate text-sm" :class="e.state === 'unavailable' ? 'text-error' : 'text-muted'">{{ e.state }}{{ e.unit ? ` ${e.unit}` : '' }}</span>
              </li>
            </ul>
          </section>

          <!-- Settings -->
          <section v-if="tab === 'settings'" class="max-w-xl space-y-8">
            <HaConnect :key="`${ha.id}-${ha.has_token}`" :node="node" :instance="ha" @done="saved" @cancel="tab = 'updates'" />
            <div v-if="ha.saved" class="rounded-xl border border-default p-4">
              <p class="font-medium">{{ ha.container ? t('homeassistant.form.removeLocal') : t('homeassistant.form.remove') }}</p>
              <p class="mt-1 text-sm text-muted">{{ t('homeassistant.form.removeHint') }}</p>
              <div class="mt-3 flex gap-2">
                <UButton v-if="!confirmRemove" color="error" variant="outline" icon="i-lucide-trash-2" :label="t('homeassistant.form.remove')" @click="confirmRemove = true" />
                <template v-else>
                  <UButton color="error" icon="i-lucide-trash-2" :label="t('homeassistant.form.remove')" @click="remove" />
                  <UButton color="neutral" variant="ghost" :label="t('homeassistant.form.cancel')" @click="confirmRemove = false" />
                </template>
              </div>
            </div>
          </section>
        </template>
      </div>
    </template>
  </UDashboardPanel>
</template>
