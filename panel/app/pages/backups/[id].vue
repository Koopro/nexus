<script setup lang="ts">
import type { Job } from '~/composables/docker'

const { t } = useI18n()
const route = useRoute()
const toast = useToast()
const id = computed(() => String(route.params.id))
const { refresh: refreshList } = useBackups()
const { can } = useMe()
const freshness = useBackupFreshness()

const { data: p, error, refresh } = usePolling(() => api<BackupDetail>(`/api/backups/${id.value}`), 5000)

// Archives at the destination: loaded on demand, because reaching a NAS can take a moment.
const archives = ref<BackupArchive[] | null>(null)
const free = ref<number | null>(null)
const archivesError = ref('')
const archivesLoading = ref(false)
async function loadArchives() {
  archivesLoading.value = true
  archivesError.value = ''
  try {
    const r = await api<{ archives: BackupArchive[]; free: number | null }>(`/api/backups/${id.value}/archives`)
    archives.value = r.archives
    free.value = r.free
  } catch (e) {
    archivesError.value = apiError(e)
  } finally {
    archivesLoading.value = false
  }
}
onMounted(loadArchives)

const job = ref<string | null>(null)
const jobOpen = ref(false)
const jobTitle = ref('')
function follow(j: string, title: string) {
  job.value = j
  jobTitle.value = title
  jobOpen.value = true
}
async function finished() {
  await refresh()
  await loadArchives()
}

async function runNow() {
  try {
    const r = await api<{ job: string }>(`/api/backups/${id.value}/run`, { method: 'POST' })
    follow(r.job, t('backups.runTitle', { name: p.value?.name }))
    await refresh()
  } catch (e) {
    toast.add({ title: t('backups.runFailed'), description: apiError(e), color: 'error' })
  }
}

const editOpen = ref(false)
const notifiers = ref<Notifier[]>([])
async function edit(): Promise<void> {
  notifiers.value = await api<Notifier[]>('/api/notifiers').catch(() => [])
  editOpen.value = true
}
async function saved() {
  editOpen.value = false
  await refresh()
  refreshList()
}

async function togglePause(): Promise<void> {
  if (!p.value) return
  const { history: _h, last: _l, next_run: _n, running: _r, target: _t, ...plan } = p.value
  try {
    await api(`/api/backups/${id.value}`, { method: 'PUT', body: { ...plan, paused: !plan.paused } })
    await refresh()
  } catch (e) {
    toast.add({ title: t('backups.form.saveFailed'), description: apiError(e), color: 'error' })
  }
}

const deleteOpen = ref(false)
async function remove() {
  try {
    await api(`/api/backups/${id.value}`, { method: 'DELETE' })
    deleteOpen.value = false
    refreshList()
    navigateTo('/backups')
  } catch (e) {
    toast.add({ title: t('backups.deleteFailed'), description: apiError(e), color: 'error' })
  }
}

const restoring = ref<BackupArchive | null>(null)
const restoreOpen = computed({ get: () => !!restoring.value, set: (v) => { if (!v) restoring.value = null } })
function restoreStarted(j: string) {
  const name = restoring.value?.name ?? ''
  restoring.value = null
  follow(j, t('backups.restore.title', { name }))
}

const drillArchive = ref<BackupArchive | null>(null)
const drillOpen = ref(false)
const drillJob = ref<string | null>(null)
const drillOutcome = ref<Job | null>(null)
function openDrill(a: BackupArchive) {
  if (drillArchive.value?.name !== a.name) {
    drillJob.value = null
    drillOutcome.value = null
  }
  drillArchive.value = a
  drillOpen.value = true
}

const menu = computed(() => [
  [
    { label: t('common.edit'), icon: 'i-lucide-pencil', onSelect: edit },
    { label: p.value?.paused ? t('backups.resume') : t('backups.pause'), icon: p.value?.paused ? 'i-lucide-play' : 'i-lucide-pause', onSelect: togglePause },
  ],
  [{ label: t('common.delete'), icon: 'i-lucide-trash-2', color: 'error' as const, onSelect: (): void => { deleteOpen.value = true } }],
])
</script>

<template>
  <UDashboardPanel id="backup">
    <template #header>
      <UDashboardNavbar :title="p?.name ?? t('backups.title')">
        <template #leading>
          <UDashboardSidebarCollapse />
          <UButton to="/backups" icon="i-lucide-arrow-left" color="neutral" variant="ghost" :aria-label="t('common.back')" />
        </template>
        <template #right>
          <UButton v-if="can('operator')" icon="i-lucide-play" :label="t('backups.runNow')" :loading="!!p?.running" :disabled="!p || !!p.running" @click="runNow" />
          <UDropdownMenu v-if="can('admin')" :items="menu">
            <UButton icon="i-lucide-ellipsis" color="neutral" variant="ghost" :aria-label="t('backups.more')" />
          </UDropdownMenu>
        </template>
      </UDashboardNavbar>
    </template>

    <template #body>
      <div class="mx-auto w-full max-w-5xl space-y-8 py-2">
        <UAlert v-if="error" color="error" variant="subtle" icon="i-lucide-circle-x" :title="t('backups.loadFailed')" :description="error" />

        <template v-if="p">
          <section>
            <div class="flex items-center gap-2.5">
              <StatusDot :status="planTone(p)" :live="true" />
              <h2 class="text-2xl font-semibold tracking-tight">
                {{ p.running ? t('backups.running') : p.last ? (p.last.ok ? t('backups.lastOk', { when: relativeTime(p.last.finished * 1000) }) : t('backups.lastFailed')) : t('backups.never') }}
              </h2>
            </div>
            <p v-if="p.last && !p.last.ok" class="mt-1 text-error">{{ p.last.error }}</p>
            <p class="mt-1 text-muted">
              {{ p.paused ? t('backups.paused') : t('backups.nextAt', { when: nextRunText(p.next_run) }) }}
            </p>
          </section>

          <section v-if="p.max_age_hours" class="rounded-xl border border-default p-4">
            <h2 class="mb-1 font-semibold">{{ t('backups.freshness.title') }}</h2>
            <BackupFreshness :status="freshness(p, !error)" :last-success="p.last_success" />
            <p class="mt-1 text-xs text-muted">{{ t('backups.freshness.notVerified') }}</p>
          </section>

          <section class="grid gap-3 sm:grid-cols-3">
            <div class="rounded-xl border border-default p-4">
              <p class="text-xs text-muted">{{ t('backups.form.what') }}</p>
              <ul class="mt-1.5 space-y-1 text-sm">
                <li v-for="i in p.items" :key="itemKey(i)" class="flex items-center gap-1.5 truncate">
                  <UIcon :name="itemIcon(i.kind)" class="size-4 shrink-0 text-muted" />
                  <span class="truncate" :class="i.kind === 'path' ? 'font-mono' : ''">{{ itemLabel(i) }}</span>
                </li>
              </ul>
            </div>
            <div class="rounded-xl border border-default p-4">
              <p class="text-xs text-muted">{{ t('backups.form.where') }}</p>
              <p class="mt-1.5 flex items-center gap-1.5 text-sm">
                <UIcon :name="destIcon(p.destination.type)" class="size-4 shrink-0 text-muted" />
                <span class="truncate font-mono">{{ p.target }}</span>
              </p>
              <p v-if="free != null" class="mt-1 text-xs text-muted">{{ t('backups.form.free', { size: formatBytes(free) }) }}</p>
            </div>
            <div class="rounded-xl border border-default p-4">
              <p class="text-xs text-muted">{{ t('backups.form.when') }}</p>
              <p class="mt-1.5 text-sm">{{ t(`backups.schedule.${p.schedule.mode}`) }}<template v-if="p.schedule.mode === 'daily' || p.schedule.mode === 'weekly'">, {{ p.schedule.time }}</template></p>
              <p class="mt-1 text-xs text-muted">{{ p.retention.keep_last ? t('backups.keeps', p.retention.keep_last) : t('backups.keepsAll') }}</p>
            </div>
          </section>

          <section>
            <div class="flex items-center justify-between gap-2">
              <h2 class="font-semibold">{{ t('backups.archives') }}</h2>
              <UButton icon="i-lucide-refresh-cw" color="neutral" variant="ghost" size="sm" :loading="archivesLoading" :aria-label="t('backups.reload')" @click="loadArchives" />
            </div>
            <UAlert v-if="archivesError" class="mt-3" color="error" variant="subtle" icon="i-lucide-circle-x" :title="t('backups.archivesFailed')" :description="archivesError" />
            <ul v-else-if="archives?.length" class="mt-3 divide-y divide-default overflow-hidden rounded-xl border border-default">
              <li v-for="a in archives" :key="a.name" class="grid grid-cols-[auto_minmax(0,1fr)_auto] items-center gap-x-3 gap-y-2 px-4 py-2.5 lg:grid-cols-[auto_minmax(0,1fr)_auto_auto]">
                <UIcon :name="isEncrypted(a) ? 'i-lucide-lock' : 'i-lucide-archive'" class="size-4 shrink-0 text-muted" :title="isEncrypted(a) ? t('backups.encrypted') : undefined" />
                <div class="min-w-0 flex-1">
                  <p class="truncate text-sm">{{ dateTime(a.time) }}</p>
                  <p class="truncate font-mono text-xs text-muted">{{ a.name }}</p>
                </div>
                <span class="num text-sm text-muted">{{ formatBytes(a.size) }}</span>
                <div v-if="can('admin')" class="col-span-3 flex flex-wrap justify-end gap-2 lg:col-span-1">
                  <UButton v-if="p.restore_drill && a.drill_volumes?.length" icon="i-lucide-flask-conical" color="neutral" variant="outline" size="sm"
                    :label="t('backups.drill.button')" :disabled="!!p.running" @click="openDrill(a)" />
                  <UButton icon="i-lucide-archive-restore" color="neutral" variant="outline" size="sm" :label="t('backups.restore.button')" :disabled="!!p.running" @click="restoring = a" />
                </div>
              </li>
            </ul>
            <p v-else-if="archives" class="mt-3 text-sm text-muted">{{ t('backups.noArchives') }}</p>
            <USkeleton v-else class="mt-3 h-14 w-full rounded-xl" />
          </section>

          <section id="backup-history">
            <h2 class="font-semibold">{{ t('backups.history') }}</h2>
            <ul v-if="p.history.length" class="mt-3 divide-y divide-default overflow-hidden rounded-xl border border-default">
              <li v-for="r in p.history" :key="r.started" class="grid grid-cols-[auto_minmax(0,1fr)_auto] items-start gap-3 px-4 py-2.5">
                <StatusDot class="mt-1.5" :status="r.ok ? (r.warnings.length ? 'warning' : 'ok') : 'error'" :label="r.ok ? t('backups.ok') : t('backups.failed')" />
                <div class="min-w-0">
                  <p class="text-sm">
                    {{ dateTime(r.started) }}
                    <span class="text-muted">· {{ t(`backups.trigger.${r.trigger}`) }} · {{ t('backups.took', { s: Math.max(0, r.finished - r.started) }) }}</span>
                  </p>
                  <p v-if="!r.ok" class="text-xs break-words text-error">{{ r.error }}</p>
                  <p v-for="w in r.warnings" :key="w" class="text-xs break-words text-warning">{{ w }}</p>
                </div>
                <span v-if="r.ok" class="num text-sm text-muted">{{ formatBytes(r.size) }}</span>
              </li>
            </ul>
            <p v-else class="mt-3 text-sm text-muted">{{ t('backups.noHistory') }}</p>
          </section>
        </template>
        <USkeleton v-else-if="!error" class="h-40 w-full rounded-xl" />
      </div>

      <UModal v-model:open="editOpen" :title="t('backups.edit')" :ui="{ content: 'sm:max-w-2xl' }">
        <template #body>
          <BackupForm v-if="p" :plan="p" :notifiers="notifiers" @saved="saved" @cancel="editOpen = false" />
        </template>
      </UModal>
      <UModal v-model:open="restoreOpen" :title="t('backups.restore.heading')" :ui="{ content: 'sm:max-w-2xl' }">
        <template #body>
          <BackupRestore v-if="p && restoring" :plan="p" :archive="restoring" @started="restoreStarted" @cancel="restoring = null" />
        </template>
      </UModal>
      <UModal v-model:open="drillOpen" :title="t('backups.drill.title')" :description="t('backups.drill.subtitle')" :ui="{ content: 'sm:max-w-2xl' }">
        <template #body>
          <BackupDrill v-if="p && drillArchive" :key="drillArchive.name" v-model:job-id="drillJob" v-model:outcome="drillOutcome" :plan="p" :archive="drillArchive" :active="drillOpen" @close="drillOpen = false" />
        </template>
      </UModal>
      <UModal v-model:open="deleteOpen" :title="t('backups.deleteTitle', { name: p?.name })" :description="t('backups.deleteText')">
        <template #footer>
          <div class="flex w-full justify-end gap-2">
            <UButton color="neutral" variant="ghost" :label="t('common.cancel')" @click="deleteOpen = false" />
            <UButton color="error" :label="t('common.delete')" @click="remove" />
          </div>
        </template>
      </UModal>
      <JobModal v-model:open="jobOpen" node="local" :job="job" :title="jobTitle" @finished="finished" />
    </template>
  </UDashboardPanel>
</template>
