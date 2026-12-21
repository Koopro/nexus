<script setup lang="ts">
type Status = 'waiting' | 'current' | 'failed' | 'overdue'
type Settings = { name: string; interval: number; grace: number; notifiers: string[] }
type Job = Settings & {
  id: string
  revision: string
  status: Status
  last_report: number | null
  next_due: number | null
}
type Created = { job: Job; token: string }

const { t } = useI18n()
const { can } = useMe()
const items = ref<Job[] | null>(null)
const loading = ref(false)
const loadedAt = ref<number | null>(null)
const listError = ref(false)
const channels = ref<{ id: string; name: string }[]>([])
const channelsFailed = ref(false)
const editOpen = ref(false)
const credentialOpen = ref(false)
const op = ref<{ kind: 'remove' | 'rotate'; job: Job } | null>(null)
const opOpen = computed({ get: () => op.value !== null, set: (open) => { if (!open) op.value = null } })
const selected = shallowRef<Job | null>(null)
const credential = shallowRef<Created | null>(null)
const revealed = ref(false)
const copied = ref<'key' | 'url' | null>(null)
const saving = ref(false)
const fault = ref<'conflict' | 'saveFailed' | null>(null)
const name = ref('')
const intervalMins = ref(1440)
const graceMins = ref(15)
const notifiers = ref<string[]>([])
const limits = computed(() => Number.isInteger(intervalMins.value) && intervalMins.value >= 1 && intervalMins.value <= 43200
  && Number.isInteger(graceMins.value) && graceMins.value >= 0 && graceMins.value <= 10080
  && new TextEncoder().encode(name.value.trim()).length <= 120 && Boolean(name.value.trim()) && notifiers.value.length <= 8)
const ordered = computed(() => [...(items.value ?? [])].sort((a, b) => {
  const attention = (x: Job) => x.status === 'failed' || x.status === 'overdue' ? 0 : x.status === 'waiting' ? 1 : 2
  return attention(a) - attention(b) || a.name.localeCompare(b.name)
}))
const reportBase = computed(() => credential.value && import.meta.client
  ? `${location.origin}/api/cron-checkin/${encodeURIComponent(credential.value.job.id)}` : '')

function tone(status: Status) {
  return status === 'current' ? 'success' : status === 'waiting' ? 'neutral' : 'error'
}

async function refresh() {
  if (loading.value) return
  loading.value = true
  listError.value = false
  try {
    items.value = await api<Job[]>('/api/cron-checks')
    loadedAt.value = Math.floor(Date.now() / 1000)
  } catch {
    // Don't present an old result as current after a failed refresh.
    items.value = null
    loadedAt.value = null
    listError.value = true
  } finally {
    loading.value = false
  }
}
onMounted(refresh)

async function openEdit(job: Job | null) {
  selected.value = job
  name.value = job?.name ?? ''
  intervalMins.value = job ? job.interval / 60 : 1440
  graceMins.value = job ? job.grace / 60 : 15
  notifiers.value = job ? [...job.notifiers] : []
  fault.value = null
  channelsFailed.value = false
  try {
    channels.value = await api<{ id: string; name: string }[]>('/api/notifiers')
  } catch {
    channels.value = []
    channelsFailed.value = true
  }
  editOpen.value = true
}
function showCredential(value: Created) {
  credential.value = value
  revealed.value = false
  copied.value = null
  credentialOpen.value = true
}
watch(credentialOpen, (open) => {
  if (!open) {
    credential.value = null
    revealed.value = false
    copied.value = null
  }
})
async function copy(which: 'key' | 'url') {
  if (!credential.value) return
  if (await copyText(which === 'key' ? credential.value.token : reportBase.value)) copied.value = which
}
function error(e: unknown) {
  fault.value = (e as { statusCode?: number }).statusCode === 409 ? 'conflict' : 'saveFailed'
}
async function save() {
  if (!limits.value || saving.value || fault.value === 'conflict') return
  saving.value = true
  fault.value = null
  const settings = { name: name.value.trim(), interval: intervalMins.value * 60, grace: graceMins.value * 60, notifiers: notifiers.value }
  try {
    if (selected.value) {
      await api(`/api/cron-checks/${encodeURIComponent(selected.value.id)}`, { method: 'PUT', body: { settings, revision: selected.value.revision } })
    } else {
      showCredential(await api<Created>('/api/cron-checks', { method: 'POST', body: settings }))
    }
    editOpen.value = false
    await refresh()
  } catch (e) {
    error(e)
  } finally {
    saving.value = false
  }
}
function confirm(kind: 'remove' | 'rotate', job: Job) {
  fault.value = null
  op.value = { kind, job }
}
async function apply() {
  if (!op.value || saving.value || fault.value === 'conflict') return
  const { kind, job } = op.value
  saving.value = true
  fault.value = null
  try {
    const path = `/api/cron-checks/${encodeURIComponent(job.id)}`
    if (kind === 'remove') {
      await api(path, { method: 'DELETE', body: { revision: job.revision } })
    } else {
      showCredential(await api<Created>(`${path}/rotate`, { method: 'POST', body: { revision: job.revision } }))
    }
    op.value = null
    await refresh()
  } catch (e) {
    error(e)
  } finally {
    saving.value = false
  }
}
function dropStale() {
  editOpen.value = false
  op.value = null
  void refresh()
}
</script>

<template>
  <div class="space-y-5">
    <section class="flex flex-wrap items-center justify-between gap-3">
      <p class="max-w-prose text-sm text-muted">{{ t('cron.summary') }}</p>
      <div class="flex items-center gap-2">
        <UTooltip :text="loadedAt ? t('cron.asOf', { time: dateTime(loadedAt) }) : t('cron.refresh')">
          <UButton color="neutral" variant="ghost" icon="i-lucide-refresh-cw" :aria-label="t('cron.refresh')" :loading="loading" @click="refresh" />
        </UTooltip>
        <UButton v-if="can('admin')" icon="i-lucide-plus" :label="t('cron.add')" :disabled="saving" @click="openEdit(null)" />
      </div>
    </section>

    <UAlert v-if="listError" color="warning" variant="subtle" icon="i-lucide-triangle-alert" :title="t('cron.loadFailed')" />
    <USkeleton v-else-if="items === null" class="h-28 rounded-xl" />
    <div v-else-if="!items.length" class="rounded-xl border border-dashed border-default px-5 py-10 text-center">
      <UIcon name="i-lucide-timer" class="size-8 text-dimmed" />
      <p class="mt-3 text-sm font-medium">{{ t('cron.empty') }}</p>
      <p class="mt-1 text-sm text-muted">{{ t('cron.emptyHint') }}</p>
    </div>
    <ul v-else class="grid gap-3 sm:grid-cols-2">
      <li v-for="job in ordered" :key="job.id" class="min-w-0 space-y-3 rounded-xl border border-default p-4">
        <div class="flex flex-wrap items-start justify-between gap-2">
          <h2 class="min-w-0 break-words font-medium">{{ job.name }}</h2>
          <UBadge :color="tone(job.status)" variant="subtle" :label="t(`cron.status.${job.status}`)" />
        </div>
        <dl class="space-y-2 text-sm">
          <div class="flex flex-wrap justify-between gap-x-3">
            <dt class="text-muted">{{ t('cron.cadence') }}</dt>
            <dd>{{ t('cron.intervalValue', { interval: formatDuration(job.interval), grace: formatDuration(job.grace) }) }}</dd>
          </div>
          <div class="flex flex-wrap justify-between gap-x-3">
            <dt class="text-muted">{{ t('cron.lastReport') }}</dt>
            <dd>{{ job.last_report ? dateTime(job.last_report) : t('cron.never') }}</dd>
          </div>
          <div class="flex flex-wrap justify-between gap-x-3">
            <dt class="text-muted">{{ t('cron.nextDue') }}</dt>
            <dd>{{ job.next_due ? dateTime(job.next_due) : t('cron.waitingForRecovery') }}</dd>
          </div>
        </dl>
        <p class="text-xs text-muted">{{ t('cron.channelsCount', job.notifiers.length) }}</p>
        <div v-if="can('admin')" class="flex flex-wrap gap-2 border-t border-default pt-3">
          <UButton size="xs" color="neutral" variant="outline" icon="i-lucide-pencil" :label="t('cron.edit')" @click="openEdit(job)" />
          <UButton size="xs" color="neutral" variant="ghost" icon="i-lucide-key" :label="t('cron.rotate')" @click="confirm('rotate', job)" />
          <UButton class="ml-auto" size="xs" color="neutral" variant="ghost" icon="i-lucide-trash-2" :aria-label="`${t('cron.remove')}: ${job.name}`" @click="confirm('remove', job)" />
        </div>
      </li>
    </ul>

    <UModal v-model:open="editOpen" :title="t(selected ? 'cron.edit' : 'cron.add')" :dismissible="!saving">
      <template #body>
        <form class="space-y-4" @submit.prevent="save">
          <UFormField :label="t('cron.name')" required>
            <UInput v-model="name" class="w-full" :disabled="saving" maxlength="120" />
          </UFormField>
          <div class="flex flex-wrap gap-2">
            <UButton
              v-for="mins in [60, 1440, 10080]" :key="mins" type="button" size="sm" :disabled="saving" :aria-pressed="intervalMins === mins"
              :color="intervalMins === mins ? 'primary' : 'neutral'" :variant="intervalMins === mins ? 'subtle' : 'outline'"
              :label="t(`cron.preset.${mins}`)" @click="intervalMins = mins"
            />
          </div>
          <div class="grid gap-3 sm:grid-cols-2">
            <UFormField :label="t('cron.interval')" :description="t('cron.intervalHint')" required>
              <UInput v-model.number="intervalMins" type="number" min="1" max="43200" step="1" class="w-full" :disabled="saving" />
            </UFormField>
            <UFormField :label="t('cron.grace')" :description="t('cron.graceHint')">
              <UInput v-model.number="graceMins" type="number" min="0" max="10080" step="1" class="w-full" :disabled="saving" />
            </UFormField>
          </div>
          <fieldset class="space-y-2">
            <legend class="text-sm font-medium">{{ t('cron.channels') }}</legend>
            <p v-if="channelsFailed" class="text-xs text-warning">{{ t('cron.channelsFailed') }}</p>
            <p v-else-if="!channels.length" class="text-xs text-muted">{{ t('cron.noChannels') }}</p>
            <template v-else>
              <label v-for="channel in channels" :key="channel.id" class="flex items-center gap-2 text-sm">
                <input v-model="notifiers" type="checkbox" :value="channel.id" class="size-4 accent-primary" :disabled="saving || (notifiers.length >= 8 && !notifiers.includes(channel.id))">
                {{ channel.name }}
              </label>
            </template>
            <UButton v-if="notifiers.length" type="button" size="xs" color="neutral" variant="ghost" :label="t('cron.clearChannels')" :disabled="saving" @click="notifiers = []" />
          </fieldset>
          <UAlert v-if="fault" color="warning" variant="subtle" :title="t(`cron.${fault}`)" />
          <div class="flex flex-wrap justify-end gap-2">
            <UButton v-if="fault === 'conflict'" type="button" color="neutral" variant="outline" class="mr-auto" :label="t('cron.refresh')" @click="dropStale" />
            <UButton type="button" color="neutral" variant="ghost" :label="t('common.cancel')" :disabled="saving" @click="editOpen = false" />
            <UButton type="submit" :label="t('common.save')" :loading="saving" :disabled="!limits || fault === 'conflict'" />
          </div>
        </form>
      </template>
    </UModal>

    <UModal v-model:open="opOpen" :title="t(op?.kind === 'remove' ? 'cron.remove' : 'cron.rotate')" :dismissible="!saving">
      <template #body>
        <div v-if="op" class="space-y-4">
          <p class="text-sm">{{ t(op.kind === 'remove' ? 'cron.removeConfirm' : 'cron.rotateConfirm', { name: op.job.name }) }}</p>
          <UAlert v-if="fault" color="warning" variant="subtle" :title="t(`cron.${fault}`)" />
          <div class="flex flex-wrap justify-end gap-2">
            <UButton v-if="fault === 'conflict'" color="neutral" variant="outline" class="mr-auto" :label="t('cron.refresh')" @click="dropStale" />
            <UButton color="neutral" variant="ghost" :label="t('common.cancel')" :disabled="saving" @click="op = null" />
            <UButton :color="op.kind === 'remove' ? 'error' : 'primary'" :label="t(`cron.${op.kind}`)" :loading="saving" :disabled="fault === 'conflict'" @click="apply" />
          </div>
        </div>
      </template>
    </UModal>

    <UModal v-model:open="credentialOpen" :title="t('cron.credential')">
      <template #body>
        <div v-if="credential" class="space-y-4">
          <UAlert color="warning" variant="subtle" icon="i-lucide-key" :title="t('cron.once')" :description="t('cron.credentialHint')" />
          <UFormField :label="t('cron.reportBase')">
            <UInput :model-value="reportBase" readonly class="w-full font-mono" />
          </UFormField>
          <UFormField :label="t('cron.credential')">
            <UInput :model-value="revealed ? credential.token : '••••••••••••••••'" readonly autocomplete="off" class="w-full font-mono" />
          </UFormField>
          <p class="text-xs text-muted">{{ t('cron.protocol') }}</p>
          <div class="flex flex-wrap gap-2">
            <UButton size="sm" color="neutral" variant="outline" :label="t(copied === 'url' ? 'cron.copied' : 'cron.copyUrl')" @click="copy('url')" />
            <UButton size="sm" color="neutral" variant="outline" :label="t(copied === 'key' ? 'cron.copied' : 'cron.copyToken')" @click="copy('key')" />
            <UButton size="sm" color="neutral" variant="ghost" :label="t(revealed ? 'cron.hide' : 'cron.reveal')" @click="revealed = !revealed" />
          </div>
        </div>
      </template>
    </UModal>
  </div>
</template>
