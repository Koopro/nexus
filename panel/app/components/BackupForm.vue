<script setup lang="ts">
import type { StackRow, VolumeRow } from '~/composables/docker'

/** Add or edit a backup plan: what, where to, when, how many to keep, who hears about it. */
const props = defineProps<{ plan?: BackupPlan | null; notifiers: Notifier[] }>()
const emit = defineEmits<{ saved: [BackupPlan]; cancel: [] }>()
const { t } = useI18n()
const toast = useToast()
const { nodes } = useNodes()

const browserTz = Intl.DateTimeFormat().resolvedOptions().timeZone || ''

function blank(): BackupPlanConfig {
  return {
    name: '',
    node: 'local',
    items: [],
    destination: { type: 'smb', host: '', share: '', path: 'nexus', username: '', password: '', domain: '', version: '3.0' },
    schedule: { mode: 'daily', every_hours: 6, time: '03:00', days: [1, 2, 3, 4, 5, 6, 7], tz: browserTz },
    retention: { keep_last: 7, keep_days: 0 },
    stop_containers: false,
    passphrase: '',
    notifiers: props.notifiers.filter((n) => n.default_on).map((n) => n.id!),
    notify_success: false,
    paused: false,
    max_age_hours: 0,
  }
}
const start = props.plan ? (JSON.parse(JSON.stringify(props.plan)) as BackupPlanConfig) : blank()
if (!start.schedule.tz) start.schedule.tz = browserTz
if (!start.schedule.days.length) start.schedule.days = [1, 2, 3, 4, 5, 6, 7]
const form = reactive<BackupPlanConfig>(start)

// ---- What
const volumes = ref<string[]>([])
const stacks = ref<string[]>([])
const sourcesError = ref('')
watch(
  () => form.node,
  async (node) => {
    sourcesError.value = ''
    const [v, s] = await Promise.allSettled([
      api<VolumeRow[]>(nodePath(node, 'volumes')),
      api<StackRow[]>(nodePath(node, 'stacks')),
    ])
    volumes.value = v.status === 'fulfilled' ? v.value.map((x) => x.name).sort() : []
    stacks.value = s.status === 'fulfilled' ? s.value.map((x) => x.name).sort() : []
    if (v.status === 'rejected') sourcesError.value = apiError(v.reason)
  },
  { immediate: true },
)
function names(kind: 'volume' | 'stack') {
  return computed<string[]>({
    get: () => form.items.filter((i) => i.kind === kind).map((i) => (i as { name: string }).name),
    set: (list) => {
      form.items = [...form.items.filter((i) => i.kind !== kind), ...list.map((name) => ({ kind, name }) as BackupItem)]
    },
  })
}
const pickedVolumes = names('volume')
const pickedStacks = names('stack')
const paths = computed<string>({
  get: () => form.items.filter((i) => i.kind === 'path').map((i) => (i as { path: string }).path).join('\n'),
  set: (text) => {
    const list = text.split('\n').map((s) => s.trim()).filter(Boolean)
    form.items = [...form.items.filter((i) => i.kind !== 'path'), ...list.map((path) => ({ kind: 'path', path }) as BackupItem)]
  },
})
const nexus = computed<boolean>({
  get: () => form.items.some((i) => i.kind === 'nexus'),
  set: (on) => {
    form.items = on ? [...form.items.filter((i) => i.kind !== 'nexus'), { kind: 'nexus' }] : form.items.filter((i) => i.kind !== 'nexus')
  },
})
const nodeItems = computed(() => nodes.value.map((n) => ({ value: n.id, label: n.name })))
const volumeItems = computed(() => [...new Set([...volumes.value, ...pickedVolumes.value])])
const stackItems = computed(() => [...new Set([...stacks.value, ...pickedStacks.value])])

// ---- Where
const destTypes = computed(() =>
  (['smb', 'nfs', 'sftp', 'local'] as const).map((v) => ({ value: v, label: t(`backups.dest.${v}`), icon: destIcon(v) })),
)
function setType(type: DestinationType) {
  if (form.destination.type === type) return
  const keep = { host: form.destination.host ?? '', path: form.destination.path ?? '' }
  form.destination = {
    smb: { type, ...keep, share: '', username: '', password: '', domain: '', version: '3.0' },
    nfs: { type, ...keep, export: '', options: '' },
    sftp: { type, ...keep, port: 22, username: '', password: '', private_key: '', host_key: '' },
    local: { type, path: '/mnt/backup' },
  }[type] as Destination
  result.value = null
}
const encrypt = ref(Boolean(form.passphrase))
// The hub sends a short placeholder instead of the stored passphrase.
const passphraseStored = computed(() => !!props.plan?.passphrase && form.passphrase === props.plan.passphrase)
const useKey = ref(Boolean(form.destination.private_key))

// ---- When
const modes = computed(() => (['daily', 'weekly', 'hours', 'off'] as const).map((v) => ({ value: v, label: t(`backups.schedule.${v}`) })))
const weekdays = computed(() =>
  [1, 2, 3, 4, 5, 6, 7].map((d) => ({ d, label: new Date(2024, 0, d).toLocaleDateString(intlLocale(), { weekday: 'short' }) })),
)
function toggleDay(d: number) {
  form.schedule.days = form.schedule.days.includes(d) ? form.schedule.days.filter((x) => x !== d) : [...form.schedule.days, d].sort()
}
const notifierItems = computed(() => props.notifiers.map((n) => ({ value: n.id!, label: n.name })))

// ---- Test and save
function payload(): Record<string, unknown> {
  const d = { ...form.destination }
  if (d.type === 'sftp') {
    if (useKey.value) d.password = ''
    else d.private_key = ''
  }
  return { ...form, destination: d, items: form.items, passphrase: encrypt.value ? form.passphrase : '', max_age_hours: form.max_age_hours || 0 }
}

const testing = ref(false)
const result = ref<{ ok: boolean; message: string } | null>(null)
async function test() {
  testing.value = true
  result.value = null
  try {
    const r = await api<{ free: number | null; host_key: string | null }>('/api/backups/test', {
      method: 'POST',
      body: { id: props.plan?.id, node: form.node, destination: payload().destination as Record<string, unknown> },
    })
    if (r.host_key && form.destination.type === 'sftp' && !form.destination.host_key) form.destination.host_key = r.host_key
    const parts = [r.free != null ? t('backups.form.free', { size: formatBytes(r.free) }) : '', r.host_key ? t('backups.form.hostKey', { key: r.host_key }) : '']
    result.value = { ok: true, message: parts.filter(Boolean).join(' · ') }
  } catch (e) {
    result.value = { ok: false, message: apiError(e) }
  } finally {
    testing.value = false
  }
}

const saving = ref(false)
async function save() {
  saving.value = true
  try {
    const p = props.plan?.id
      ? await api<BackupPlan>(`/api/backups/${props.plan.id}`, { method: 'PUT', body: payload() })
      : await api<BackupPlan>('/api/backups', { method: 'POST', body: payload() })
    emit('saved', p)
  } catch (e) {
    toast.add({ title: t('backups.form.saveFailed'), description: apiError(e), color: 'error' })
  } finally {
    saving.value = false
  }
}
</script>

<template>
  <form class="space-y-5" @submit.prevent="save">
    <div class="grid grid-cols-[1fr_12rem] gap-3">
      <UFormField :label="t('common.name')" required>
        <UInput v-model="form.name" class="w-full" :placeholder="t('backups.form.namePlaceholder')" autofocus />
      </UFormField>
      <UFormField :label="t('backups.form.machine')">
        <USelect v-model="form.node" :items="nodeItems" class="w-full" />
      </UFormField>
    </div>

    <fieldset class="space-y-3">
      <legend class="mb-2 text-sm font-medium text-highlighted">{{ t('backups.form.what') }}</legend>
      <UFormField :label="t('backups.form.volumes')" :help="sourcesError || undefined">
        <USelectMenu v-model="pickedVolumes" :items="volumeItems" multiple class="w-full" :placeholder="t('backups.form.pickVolumes')" icon="i-lucide-hard-drive" />
      </UFormField>
      <UFormField :label="t('backups.form.stacks')" :help="t('backups.form.stacksHelp')">
        <USelectMenu v-model="pickedStacks" :items="stackItems" multiple class="w-full" :placeholder="t('backups.form.pickStacks')" icon="i-lucide-layers" />
      </UFormField>
      <UFormField :label="t('backups.form.paths')" :hint="t('uptime.form.optional')" :help="t('backups.form.pathsHelp')">
        <UTextarea v-model="paths" :rows="2" autoresize class="w-full font-mono" placeholder="/etc/nginx&#10;/opt/appdata" />
      </UFormField>
      <USwitch v-model="nexus" :label="t('backups.form.nexus')" :description="t('backups.form.nexusHelp')" />
    </fieldset>

    <fieldset class="space-y-3">
      <legend class="mb-2 text-sm font-medium text-highlighted">{{ t('backups.form.where') }}</legend>
      <div class="grid grid-cols-4 gap-1.5">
        <button
          v-for="d in destTypes"
          :key="d.value"
          type="button"
          class="flex flex-col items-center gap-1 rounded-lg border px-1 py-2 text-xs transition-colors"
          :class="form.destination.type === d.value ? 'border-primary bg-primary/5 text-highlighted' : 'border-default text-muted hover:bg-elevated/50'"
          @click="setType(d.value)"
        >
          <UIcon :name="d.icon" class="size-4" />
          {{ d.label }}
        </button>
      </div>

      <template v-if="form.destination.type === 'smb'">
        <div class="grid grid-cols-2 gap-3">
          <UFormField :label="t('backups.form.host')" required>
            <UInput v-model="form.destination.host" class="w-full font-mono" placeholder="192.168.1.20" />
          </UFormField>
          <UFormField :label="t('backups.form.share')" required>
            <UInput v-model="form.destination.share" class="w-full font-mono" placeholder="backup" />
          </UFormField>
          <UFormField :label="t('backups.form.user')">
            <UInput v-model="form.destination.username" class="w-full" autocomplete="off" />
          </UFormField>
          <UFormField :label="t('backups.form.password')">
            <UInput v-model="form.destination.password" type="password" class="w-full" autocomplete="new-password" />
          </UFormField>
        </div>
        <UFormField :label="t('backups.form.folder')" :hint="t('uptime.form.optional')">
          <UInput v-model="form.destination.path" class="w-full font-mono" placeholder="nexus" />
        </UFormField>
        <p class="text-xs text-muted">{{ t('backups.form.mountHelp') }}</p>
      </template>

      <template v-else-if="form.destination.type === 'nfs'">
        <div class="grid grid-cols-2 gap-3">
          <UFormField :label="t('backups.form.host')" required>
            <UInput v-model="form.destination.host" class="w-full font-mono" placeholder="192.168.1.20" />
          </UFormField>
          <UFormField :label="t('backups.form.export')" required>
            <UInput v-model="form.destination.export" class="w-full font-mono" placeholder="/volume1/backup" />
          </UFormField>
          <UFormField :label="t('backups.form.folder')" :hint="t('uptime.form.optional')">
            <UInput v-model="form.destination.path" class="w-full font-mono" placeholder="nexus" />
          </UFormField>
          <UFormField :label="t('backups.form.options')" :hint="t('uptime.form.optional')">
            <UInput v-model="form.destination.options" class="w-full font-mono" placeholder="nfsvers=4.1" />
          </UFormField>
        </div>
        <p class="text-xs text-muted">{{ t('backups.form.mountHelp') }}</p>
      </template>

      <template v-else-if="form.destination.type === 'sftp'">
        <div class="grid grid-cols-[1fr_6rem] gap-3">
          <UFormField :label="t('backups.form.host')" required>
            <UInput v-model="form.destination.host" class="w-full font-mono" placeholder="nas.local" />
          </UFormField>
          <UFormField label="Port">
            <UInputNumber v-model="form.destination.port" :min="1" :max="65535" class="w-full" />
          </UFormField>
        </div>
        <div class="grid grid-cols-2 gap-3">
          <UFormField :label="t('backups.form.user')" required>
            <UInput v-model="form.destination.username" class="w-full" autocomplete="off" />
          </UFormField>
          <UFormField :label="t('backups.form.folder')" :hint="t('uptime.form.optional')">
            <UInput v-model="form.destination.path" class="w-full font-mono" placeholder="backups/nexus" />
          </UFormField>
        </div>
        <USwitch v-model="useKey" :label="t('backups.form.useKey')" />
        <UFormField v-if="useKey" :label="t('backups.form.privateKey')" required>
          <UTextarea v-model="form.destination.private_key" :rows="3" class="w-full font-mono text-xs" placeholder="-----BEGIN OPENSSH PRIVATE KEY-----" />
        </UFormField>
        <UFormField v-else :label="t('backups.form.password')" required>
          <UInput v-model="form.destination.password" type="password" class="w-full" autocomplete="new-password" />
        </UFormField>
        <UFormField v-if="form.destination.host_key" :label="t('backups.form.pinnedKey')" :help="t('backups.form.pinnedKeyHelp')">
          <div class="flex gap-2">
            <UInput :model-value="form.destination.host_key" readonly class="flex-1 font-mono text-xs" />
            <UButton color="neutral" variant="outline" :label="t('backups.form.forgetKey')" @click="form.destination.host_key = ''" />
          </div>
        </UFormField>
      </template>

      <template v-else>
        <UFormField :label="t('backups.form.localPath')" required :help="t('backups.form.localHelp')">
          <UInput v-model="form.destination.path" class="w-full font-mono" placeholder="/mnt/backup" />
        </UFormField>
      </template>

      <UAlert
        v-if="result"
        :color="result.ok ? 'success' : 'error'"
        variant="subtle"
        :icon="result.ok ? 'i-lucide-circle-check' : 'i-lucide-circle-x'"
        :title="result.ok ? t('backups.form.testOk') : t('backups.form.testFailed')"
        :description="result.message || undefined"
      />

      <USwitch v-model="encrypt" :label="t('backups.form.encrypt')" :description="t('backups.form.encryptHelp')" />
      <template v-if="encrypt">
        <UFormField :label="t('backups.form.passphrase')" :help="t('backups.form.passphraseHelp')" required>
          <UInput v-model="form.passphrase" type="password" class="w-full" autocomplete="new-password" required :minlength="passphraseStored ? undefined : 12" />
        </UFormField>
        <p class="flex gap-1.5 text-xs text-warning"><UIcon name="i-lucide-triangle-alert" class="mt-0.5 size-3.5 shrink-0" />{{ t('backups.form.passphraseWarn') }}</p>
      </template>
    </fieldset>

    <fieldset class="space-y-3">
      <legend class="mb-2 text-sm font-medium text-highlighted">{{ t('backups.form.when') }}</legend>
      <div class="grid grid-cols-2 gap-3">
        <UFormField :label="t('backups.form.repeat')">
          <USelect v-model="form.schedule.mode" :items="modes" class="w-full" />
        </UFormField>
        <UFormField v-if="form.schedule.mode === 'hours'" :label="t('backups.form.everyHours')">
          <UInputNumber v-model="form.schedule.every_hours" :min="1" :max="168" class="w-full" />
        </UFormField>
        <UFormField v-else-if="form.schedule.mode !== 'off'" :label="t('backups.form.time')" :help="form.schedule.tz">
          <UInput v-model="form.schedule.time" type="time" class="w-full" />
        </UFormField>
      </div>
      <div v-if="form.schedule.mode === 'weekly'" class="flex flex-wrap gap-1.5">
        <UButton
          v-for="w in weekdays"
          :key="w.d"
          size="sm"
          :color="form.schedule.days.includes(w.d) ? 'primary' : 'neutral'"
          :variant="form.schedule.days.includes(w.d) ? 'subtle' : 'outline'"
          :label="w.label"
          @click="toggleDay(w.d)"
        />
      </div>
      <div class="grid grid-cols-2 gap-3">
        <UFormField :label="t('backups.form.keepLast')" :help="t('backups.form.keepLastHelp')">
          <UInputNumber v-model="form.retention.keep_last" :min="0" :max="1000" class="w-full" />
        </UFormField>
        <UFormField :label="t('backups.form.keepDays')" :help="t('backups.form.keepDaysHelp')">
          <UInputNumber v-model="form.retention.keep_days" :min="0" :max="3650" class="w-full" />
        </UFormField>
      </div>
      <UFormField :label="t('backups.freshness.maxAge')" :help="t('backups.freshness.maxAgeHelp')">
        <UInputNumber v-model="form.max_age_hours" :min="0" :max="8760" class="w-full" />
      </UFormField>
      <USwitch v-model="form.stop_containers" :label="t('backups.form.stop')" :description="t('backups.form.stopHelp')" />
    </fieldset>

    <fieldset class="space-y-3">
      <legend class="mb-2 text-sm font-medium text-highlighted">{{ t('backups.form.notify') }}</legend>
      <USelectMenu
        v-if="notifierItems.length"
        v-model="form.notifiers"
        :items="notifierItems"
        value-key="value"
        multiple
        class="w-full"
        :placeholder="t('backups.form.notifyNone')"
      />
      <p v-else class="text-sm text-muted">
        {{ t('backups.form.noChannels') }}
        <NuxtLink to="/monitors?tab=notifications" class="text-primary underline-offset-2 hover:underline">{{ t('backups.form.addChannel') }}</NuxtLink>
      </p>
      <USwitch v-if="form.notifiers.length" v-model="form.notify_success" :label="t('backups.form.notifySuccess')" />
    </fieldset>

    <div class="flex justify-end gap-2 pt-2">
      <UButton color="neutral" variant="outline" icon="i-lucide-plug-zap" :loading="testing" :label="t('backups.form.test')" @click="test" />
      <span class="flex-1" />
      <UButton color="neutral" variant="ghost" :label="t('common.cancel')" @click="emit('cancel')" />
      <UButton type="submit" :loading="saving" :label="plan?.id ? t('common.save') : t('backups.form.add')" />
    </div>
  </form>
</template>
