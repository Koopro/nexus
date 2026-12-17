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
const confirm = ref('')
const nodeItems = computed(() => nodes.value.map((n) => ({ value: n.id, label: n.name })))
const picked = computed(() => rows.filter((r) => r.on))
// Putting files back where they came from replaces what is there now.
const overwrites = computed(() => picked.value.some((r) => !r.target.trim()))
const ready = computed(() => picked.value.length > 0 && (!overwrites.value || confirm.value.trim().toLowerCase() === t('backups.restore.word').toLowerCase()))

function placeholder(kind: BackupItem['kind']) {
  return kind === 'volume' ? t('backups.restore.sameVolume') : t('backups.restore.samePlace')
}

const busy = ref(false)
async function start() {
  busy.value = true
  try {
    const r = await api<{ job: string }>(`/api/backups/${props.plan.id}/restore`, {
      method: 'POST',
      body: {
        file: props.archive.name,
        node: node.value,
        stop_containers: stop.value,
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
  <form class="space-y-4" @submit.prevent="start">
    <p class="text-sm text-muted">{{ t('backups.restore.from', { date: dateTime(archive.time), size: formatBytes(archive.size) }) }}</p>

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
      <USwitch v-model="stop" :label="t('backups.restore.stop')" />
    </div>

    <UAlert
      v-if="overwrites && picked.length"
      color="warning"
      variant="subtle"
      icon="i-lucide-triangle-alert"
      :title="t('backups.restore.overwriteTitle')"
      :description="t('backups.restore.overwriteText')"
    />
    <UFormField v-if="overwrites && picked.length" :label="t('backups.restore.confirm', { word: t('backups.restore.word') })">
      <UInput v-model="confirm" class="w-full" autocomplete="off" />
    </UFormField>

    <div class="flex justify-end gap-2 pt-2">
      <UButton color="neutral" variant="ghost" :label="t('common.cancel')" @click="emit('cancel')" />
      <UButton type="submit" :color="overwrites ? 'error' : 'primary'" icon="i-lucide-archive-restore" :loading="busy" :disabled="!ready" :label="t('backups.restore.start')" />
    </div>
  </form>
</template>
