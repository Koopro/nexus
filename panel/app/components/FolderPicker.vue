<script setup lang="ts">
/** Picks a folder on a machine by clicking through it; typing a path works too. */
const path = defineModel<string>({ required: true })
const props = defineProps<{ node: string }>()
const { t } = useI18n()

const open = ref(false)
const here = ref('/')
const folders = ref<string[]>([])
const error = ref<string | null>(null)
const busy = ref(false)
const fresh = ref('')

async function go(to: string): Promise<boolean> {
  busy.value = true
  error.value = null
  try {
    const res = await api<{ path: string; folders: string[] }>(nodePath(props.node, `apps/folders?path=${encodeURIComponent(to)}`))
    here.value = res.path
    folders.value = res.folders
    return true
  } catch (e) {
    error.value = apiError(e)
    return false
  } finally {
    busy.value = false
  }
}
async function show() {
  open.value = true
  // The suggested folder may not exist yet; then start at the top.
  if (!(await go(path.value || '/'))) await go('/')
}
const join = (name: string) => `${here.value === '/' ? '' : here.value}/${name}`
const parent = computed(() => here.value.replace(/\/[^/]*$/, '') || '/')
function choose(p: string) {
  path.value = p
  fresh.value = ''
  open.value = false
}
const newOk = computed(() => !fresh.value.includes('/') && validFolder(join(fresh.value.trim())))
</script>

<template>
  <div>
    <div class="flex gap-2">
      <UInput v-model="path" class="min-w-0 flex-1" :aria-label="t('apps.folder.path')" />
      <UButton icon="i-lucide-folder-open" :label="t('apps.folder.browse')" color="neutral" variant="outline" @click="open ? (open = false) : show()" />
    </div>
    <div v-if="open" class="mt-2 rounded-lg border border-default">
      <div class="flex items-center gap-1 border-b border-default px-2 py-1.5">
        <UButton icon="i-lucide-arrow-up" color="neutral" variant="ghost" size="sm" :disabled="here === '/' || busy" :aria-label="t('apps.folder.up')" @click="go(parent)" />
        <span class="min-w-0 flex-1 truncate text-sm">{{ here === '/' ? t('apps.folder.top') : here }}</span>
        <UButton v-if="here !== '/'" size="sm" :label="t('apps.folder.use')" @click="choose(here)" />
      </div>
      <p v-if="error" class="px-3 py-2 text-sm text-error">{{ error }}</p>
      <ul v-else class="max-h-52 overflow-y-auto py-1">
        <li v-for="f in folders" :key="f">
          <button type="button" class="flex w-full items-center gap-2 px-3 py-1.5 text-left text-sm hover:bg-elevated/60" :disabled="busy" @click="go(join(f))">
            <UIcon name="i-lucide-folder" class="size-4 shrink-0 text-muted" />
            <span class="truncate">{{ f }}</span>
          </button>
        </li>
        <li v-if="!folders.length && !busy" class="px-3 py-2 text-sm text-muted">{{ t('apps.folder.empty') }}</li>
      </ul>
      <div v-if="here !== '/'" class="flex gap-2 border-t border-default p-2">
        <UInput v-model="fresh" size="sm" class="min-w-0 flex-1" :placeholder="t('apps.folder.newName')" :aria-label="t('apps.folder.newName')" @keydown.enter.prevent="fresh.trim() && newOk && choose(join(fresh.trim()))" />
        <UButton size="sm" color="neutral" variant="outline" :label="t('apps.folder.create')" :disabled="!fresh.trim() || !newOk" @click="choose(join(fresh.trim()))" />
      </div>
    </div>
  </div>
</template>
