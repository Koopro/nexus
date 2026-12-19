<script setup lang="ts">
import type { Job } from '~/composables/docker'

const props = defineProps<{ plan: BackupDetail; archive: BackupArchive; active: boolean }>()
const emit = defineEmits<{ close: [] }>()
const { t } = useI18n()
const engine = ref<'postgresql' | 'mongodb'>('postgresql')
const volumes = computed(() => props.archive.drill_volumes ?? [])
const volume = ref(volumes.value[0] ?? '')
const database = ref('app')
const collection = ref('')
const error = ref('')
const starting = ref(false)
const jobId = defineModel<string | null>('jobId', { required: true })
const outcome = defineModel<Job | null>('outcome', { required: true })
const canStart = computed(() => props.active && !starting.value && !props.plan.running
  && volumes.value.includes(volume.value)
  && /^[a-z0-9][a-z0-9_]{0,31}$/i.test(database.value)
  && !['admin', 'config', 'local', 'postgres', 'template0', 'template1'].includes(database.value)
  && /^[a-z0-9][a-z0-9_]{0,62}$/i.test(collection.value))
const result = computed(() => outcome.value?.result)
const message = computed(() => {
  const value = result.value
  if (!value) return 'unknown'
  if (value.cleanup === false) return 'cleanup'
  switch (value.status) {
    case 'verified': return value.verified === true && value.restored === true && value.cleanup === true && outcome.value?.state === 'ok' ? 'verified' : 'unknown'
    case 'unverified': return 'unverified'
    case 'archive': return 'archiveFailed'
    case 'isolated': return 'isolationFailed'
    case 'space': return 'space'
    case 'unavailable': return 'imageUnavailable'
    default: return 'unknown'
  }
})
const items = [
  { label: 'PostgreSQL 17', value: 'postgresql' },
  { label: 'MongoDB 8', value: 'mongodb' },
]
const progress = computed(() => [
  { name: t('backups.drill.restored'), yes: result.value?.restored },
  { name: t('backups.drill.checked'), yes: result.value?.verified },
  { name: t('backups.drill.cleaned'), yes: result.value?.cleanup },
])
let timer: ReturnType<typeof setTimeout> | undefined
let generation = 0

async function run() {
  if (!canStart.value || jobId.value) return
  error.value = ''
  starting.value = true
  try {
    const reply = await api<{ job: string }>(`/api/backups/${props.plan.id}/restore-drill`, {
      method: 'POST',
      body: { file: props.archive.name, engine: engine.value, volume: volume.value, database: database.value, collection: collection.value },
    })
    if (!reply.job || !/^[a-f0-9]{16}$/.test(reply.job)) throw new Error(t('backups.drill.unknown'))
    jobId.value = reply.job
  } catch (e) {
    error.value = apiError(e)
  } finally {
    starting.value = false
  }
}

async function follow(id: string, version: number, tries = 0) {
  try {
    const job = await api<Job>(nodePath('local', `jobs/${id}`))
    if (version !== generation) return
    error.value = ''
    if (job.state !== 'running') {
      outcome.value = job
      return
    }
    tries = 0
  } catch {
    if (version !== generation) return
    if (++tries >= 5) {
      error.value = t('backups.drill.lost')
      return
    }
  }
  timer = setTimeout(() => follow(id, version, tries), 1300)
}

function startFollowing() {
  clearTimeout(timer)
  const version = ++generation
  if (props.active && jobId.value && !outcome.value) void follow(jobId.value, version)
}

watch([jobId, () => props.active], startFollowing, { immediate: true })
onBeforeUnmount(() => {
  clearTimeout(timer)
  generation++
})
</script>

<template>
  <div class="space-y-5">
    <div class="rounded-xl border border-default bg-elevated/50 px-3.5 py-3">
      <dl class="grid gap-x-7 gap-y-3 sm:grid-cols-2">
        <div class="min-w-0">
          <dt class="text-xs text-muted">{{ t('backups.drill.archive') }}</dt>
          <dd class="mt-1 break-all font-mono text-xs font-medium">{{ archive.name }}</dd>
          <dd class="mt-0.5 text-xs text-muted">{{ formatBytes(archive.size) }} · {{ dateTime(archive.time) }}</dd>
        </div>
        <div>
          <dt class="text-xs text-muted">{{ t('backups.drill.target') }}</dt>
          <dd class="mt-1 flex items-center gap-1.5 text-sm font-medium">
            <UIcon name="i-lucide-shield-check" class="size-4 text-primary" />
            {{ t('backups.drill.isolated') }}
          </dd>
        </div>
      </dl>
    </div>

    <template v-if="!jobId">
      <p class="text-sm leading-relaxed text-muted">{{ t('backups.drill.intro') }}</p>
      <form class="space-y-4" @submit.prevent="run">
        <div class="grid gap-3 sm:grid-cols-2">
          <UFormField :label="t('backups.drill.engine')">
            <USelect v-model="engine" :items="items" class="w-full" :disabled="starting" />
          </UFormField>
          <UFormField :label="t('backups.drill.volume')">
            <USelect v-model="volume" :items="volumes" class="w-full" :disabled="starting" />
          </UFormField>
          <UFormField :label="t('backups.drill.database')">
            <UInput v-model.trim="database" :maxlength="32" class="w-full" :disabled="starting" autocomplete="off" />
          </UFormField>
          <UFormField :label="t(engine === 'postgresql' ? 'backups.drill.table' : 'backups.drill.collection')">
            <UInput v-model.trim="collection" :maxlength="63" class="w-full" :disabled="starting" placeholder="notes" autocomplete="off" />
          </UFormField>
        </div>
        <p class="text-xs leading-relaxed text-muted">{{ t('backups.drill.limits') }}</p>
        <UAlert v-if="error" color="error" variant="subtle" icon="i-lucide-circle-alert" :description="error" />
        <div class="flex flex-wrap justify-end gap-2">
          <UButton color="neutral" variant="ghost" :label="t('common.cancel')" @click="emit('close')" />
          <UButton type="submit" icon="i-lucide-flask-conical" :label="t('backups.drill.start')" :loading="starting" :disabled="!canStart" />
        </div>
      </form>
    </template>

    <template v-else>
      <UAlert v-if="outcome" :color="message === 'verified' ? 'success' : 'warning'" variant="subtle"
        :icon="message === 'verified' ? 'i-lucide-circle-check' : 'i-lucide-circle-alert'"
        :ui="{ title: 'text-default', description: 'text-muted' }"
        :title="t(`backups.drill.${message}`)" :description="t(`backups.drill.${message}Note`)" />
      <UAlert v-else color="neutral" variant="subtle" icon="i-lucide-hourglass"
        :title="t('backups.drill.running')" :description="t('backups.drill.runningNote')" />
      <ol v-if="outcome" class="space-y-2 rounded-xl border border-default p-3.5">
        <li v-for="step in progress" :key="step.name" class="flex items-center gap-2.5 text-sm">
          <UIcon :name="step.yes === true ? 'i-lucide-circle-check' : 'i-lucide-minus-circle'" class="size-4 shrink-0" :class="step.yes === true ? 'text-success' : 'text-muted'" />
          <span>{{ step.name }}</span>
          <span v-if="step.yes !== true" class="ml-auto shrink-0 text-xs text-muted">{{ t('backups.drill.notConfirmed') }}</span>
        </li>
      </ol>
      <p v-if="result?.resource" class="break-all font-mono text-xs text-muted">{{ result.resource }}</p>
      <UAlert v-if="error" color="warning" variant="subtle" icon="i-lucide-circle-help" :description="error" />
      <div class="flex justify-end gap-2">
        <UButton v-if="error" color="neutral" variant="outline" :label="t('backups.drill.resume')" @click="startFollowing" />
        <UButton color="neutral" variant="ghost" :label="t('docker.job.close')" @click="emit('close')" />
      </div>
    </template>
  </div>
</template>
