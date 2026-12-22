<script setup lang="ts">
/** Pick what to put back from one archive, and where. Starts the restore as a job. */
const props = defineProps<{ plan: BackupPlan; archive: BackupArchive }>()
const emit = defineEmits<{ started: [job: string]; cancel: [] }>()
const { t } = useI18n()
const toast = useToast()
const { nodes } = useNodes()

const rows = reactive(props.archive.items.map((item) => ({ item, on: true, target: '' })))
const node = ref(props.plan.node)
const stop = ref(true)
const passphrase = ref('')
const confirm = ref('')
const reviewing = ref(false)
const nodeItems = computed(() => nodes.value.map((n) => ({ value: n.id, label: n.name })))
const picked = computed(() => rows.filter((r) => r.on))
const canPause = computed(() => picked.value.some((r) => r.item.kind === 'volume' || r.item.kind === 'stack'))
// Putting files back where they came from replaces what is there now.
const overwrites = computed(() => picked.value.some((r) => !r.target.trim()))
const confirmed = computed(() => confirm.value.trim().toLowerCase() === t('backups.restore.word').toLowerCase())
const selectedNode = computed(() => nodeItems.value.find((n) => n.value === node.value))
const ready = computed(() => !!selectedNode.value && picked.value.length > 0)
function review() {
  if (!ready.value || busy.value) return
  confirm.value = ''
  reviewing.value = true
}
function edit() {
  confirm.value = ''
  reviewing.value = false
}

function previewTarget(item: BackupItem, value: string) {
  const target = value.trim()
  if (!target) return placeholder(item.kind)
  if (item.kind === 'path') return [target.replace(/\/+$/, ''), item.path.replace(/^\/+/, '')].join('/')
  if (item.kind === 'nexus') return `${target} (nexus.toml, data/)`
  return target
}

function placeholder(kind: BackupItem['kind']) {
  return kind === 'volume' ? t('backups.restore.sameVolume') : t('backups.restore.samePlace')
}

const busy = ref(false)
async function start() {
  if (!reviewing.value || !ready.value || !confirmed.value || busy.value) return
  busy.value = true
  try {
    const r = await api<{ job: string }>(`/api/backups/${props.plan.id}/restore`, {
      method: 'POST',
      body: {
        file: props.archive.name,
        node: node.value,
        passphrase: passphrase.value,
        stop_containers: canPause.value && stop.value,
        items: picked.value.map((r) => ({ ...r.item, target: r.target.trim() })),
      },
    })
    emit('started', r.job)
  } catch (e) {
    toast.add({ title: t('backups.restore.failed'), description: apiError(e), color: 'error' })
  } finally {
    busy.value = false
  }
}
</script>

<template>
  <form class="space-y-4" @submit.prevent="reviewing ? start() : review()">
    <p class="text-sm text-muted">{{ t('backups.restore.from', { date: dateTime(archive.time), size: formatBytes(archive.size) }) }}</p>

    <template v-if="!reviewing">
      <ul class="divide-y divide-default rounded-lg border border-default">
        <li v-for="r in rows" :key="itemKey(r.item)" class="grid grid-cols-[auto_minmax(0,1fr)] items-center gap-x-3 gap-y-2 px-3 py-2.5 sm:grid-cols-[auto_minmax(0,1fr)_16rem]">
          <UCheckbox v-model="r.on" />
          <p class="flex min-w-0 items-center gap-1.5 truncate text-sm">
            <UIcon :name="itemIcon(r.item.kind)" class="size-4 shrink-0 text-muted" />
            <span class="truncate" :class="r.item.kind === 'path' ? 'font-mono' : ''">{{ itemLabel(r.item) }}</span>
          </p>
          <UInput v-model="r.target" :disabled="!r.on" size="sm" class="col-span-2 w-full font-mono sm:col-span-1" :placeholder="placeholder(r.item.kind)" />
        </li>
      </ul>
      <p class="text-xs text-muted">{{ t('backups.restore.targetHelp') }}</p>

      <div class="grid grid-cols-2 items-end gap-3">
        <UFormField :label="t('backups.restore.onMachine')">
          <USelect v-model="node" :items="nodeItems" class="w-full" />
        </UFormField>
        <USwitch v-if="canPause" v-model="stop" :label="t('backups.restore.stop')" />
      </div>

      <UFormField v-if="isEncrypted(archive)" :label="t('backups.restore.passphrase')" :hint="t('uptime.form.optional')" :help="t('backups.restore.passphraseHelp')">
        <UInput v-model="passphrase" type="password" class="w-full" autocomplete="off" />
      </UFormField>

      <div class="flex justify-end gap-2 pt-2">
        <UButton type="button" color="neutral" variant="ghost" :label="t('common.cancel')" @click="emit('cancel')" />
        <UButton type="submit" :disabled="!ready" :label="t('backups.restore.review')" />
      </div>
    </template>

    <template v-else>
      <div class="space-y-2 rounded-lg border border-default p-3 text-sm">
        <p><strong>{{ t('backups.restore.onMachine') }}:</strong> {{ selectedNode?.label }} <code v-if="selectedNode">({{ selectedNode.value }})</code></p>
        <p v-if="canPause && stop">{{ t('backups.restore.stop') }}</p>
        <ul class="list-disc space-y-1 pl-5">
          <li v-for="r in picked" :key="itemKey(r.item)" class="break-all">
            {{ itemLabel(r.item) }} → <code>{{ previewTarget(r.item, r.target) }}</code>
          </li>
        </ul>
      </div>
      <UAlert
        color="warning"
        variant="subtle"
        icon="i-lucide-triangle-alert"
        :title="t('backups.restore.overwriteTitle')"
        :description="t('backups.restore.overwriteText')"
      />
      <UFormField :label="t('backups.restore.confirm', { word: t('backups.restore.word') })">
        <UInput v-model="confirm" class="w-full" autocomplete="off" :disabled="busy" />
      </UFormField>

      <div class="flex justify-end gap-2 pt-2">
        <UButton type="button" color="neutral" variant="ghost" :disabled="busy" :label="t('backups.restore.edit')" @click="edit" />
        <UButton type="submit" :color="overwrites ? 'error' : 'primary'" icon="i-lucide-archive-restore" :loading="busy" :disabled="!ready || !confirmed" :label="t('backups.restore.start')" />
      </div>
    </template>
  </form>
</template>
