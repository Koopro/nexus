<script setup lang="ts">
import type { AppWidget, WidgetType } from '~/composables/useDashboard'

/** The widget catalog, plus apps found in running containers that are not on the board yet. */
const open = defineModel<boolean>('open', { default: false })
const props = defineProps<{ existingUrls: string[] }>()
const emit = defineEmits<{ pick: [type: WidgetType]; apps: [apps: Partial<AppWidget>[]] }>()
const { t } = useI18n()
const { list } = useFleet()

const types: { type: WidgetType; icon: string }[] = [
  { type: 'app', icon: 'i-lucide-app-window' },
  { type: 'bookmarks', icon: 'i-lucide-bookmark' },
  { type: 'health', icon: 'i-lucide-heart-pulse' },
  { type: 'machine', icon: 'i-lucide-server' },
  { type: 'containers', icon: 'i-lucide-container' },
  { type: 'clock', icon: 'i-lucide-clock' },
  { type: 'search', icon: 'i-lucide-search' },
  { type: 'notes', icon: 'i-lucide-sticky-note' },
  { type: 'wake', icon: 'i-lucide-sunrise' },
  { type: 'plugin', icon: 'i-lucide-puzzle' },
]

function hostOf(url: string | null, local: boolean) {
  if (local || !url) return location.hostname
  try {
    return new URL(url).hostname
  } catch {
    return location.hostname
  }
}
/** "lscr.io/linuxserver/jellyfin:10.9" → "jellyfin" */
function imageName(image: string) {
  return (image.split('/').pop() ?? image).split(/[:@]/)[0]!
}
const PROTOCOLS = new Set(['tcp'])
const found = computed(() => {
  const have = new Set(props.existingUrls)
  const out: (Partial<AppWidget> & { key: string; where: string })[] = []
  for (const s of list.value) {
    for (const c of s.containers ?? []) {
      if (c.state !== 'running') continue
      const port = c.ports.find((p) => PROTOCOLS.has(p.split('/')[1] ?? 'tcp'))
      if (!port) continue
      const pub = port.split('→')[0]
      const priv = Number(port.split('→')[1]?.split('/')[0])
      const scheme = [443, 8443, 9443].includes(priv) ? 'https' : 'http'
      const url = `${scheme}://${hostOf(s.node.url, s.node.local)}:${pub}`
      if (have.has(url)) continue
      const name = c.compose_service ?? c.name
      out.push({ key: `${s.node.id}/${c.id}`, where: s.node.name, name: name.charAt(0).toUpperCase() + name.slice(1), url, icon: iconSlug(imageName(c.image)), ping: true })
    }
  }
  return out
})
const chosen = ref<Set<string>>(new Set())
watch(open, (o) => o && (chosen.value = new Set()))
function toggle(k: string) {
  const s = new Set(chosen.value)
  if (s.has(k)) s.delete(k)
  else s.add(k)
  chosen.value = s
}
function addChosen() {
  emit('apps', found.value.filter((f) => chosen.value.has(f.key)).map(({ key: _k, where: _w, ...app }) => app))
  open.value = false
}
function pick(type: WidgetType) {
  emit('pick', type)
  open.value = false
}
</script>

<template>
  <UModal v-model:open="open" :title="t('dashboard.add.title')" :ui="{ content: 'max-w-2xl' }">
    <template #body>
      <div class="grid gap-2 sm:grid-cols-2">
        <button
          v-for="x in types"
          :key="x.type"
          type="button"
          class="flex items-start gap-3 rounded-lg border border-default p-3 text-left transition hover:border-accented hover:bg-elevated/50"
          @click="pick(x.type)"
        >
          <span class="flex size-9 shrink-0 items-center justify-center rounded-md bg-elevated"><UIcon :name="x.icon" class="size-5 text-primary" /></span>
          <span class="min-w-0">
            <span class="block text-sm font-medium">{{ t(`dashboard.types.${x.type}.name`) }}</span>
            <span class="block text-xs text-muted">{{ t(`dashboard.types.${x.type}.desc`) }}</span>
          </span>
        </button>
      </div>

      <template v-if="found.length">
        <h3 class="mt-6 text-sm font-medium">{{ t('dashboard.add.fromContainers') }}</h3>
        <p class="text-xs text-muted">{{ t('dashboard.add.fromContainersHint') }}</p>
        <ul class="mt-2 max-h-64 divide-y divide-default overflow-y-auto rounded-lg border border-default">
          <li v-for="f in found" :key="f.key">
            <label class="flex cursor-pointer items-center gap-3 px-3 py-2 hover:bg-elevated/50">
              <UCheckbox :model-value="chosen.has(f.key)" @update:model-value="toggle(f.key)" />
              <AppIcon :icon="f.icon" :name="f.name!" :url="f.url" size="sm" />
              <span class="min-w-0 flex-1 truncate text-sm">{{ f.name }}</span>
              <span class="truncate font-mono text-xs text-muted">{{ f.url }}</span>
              <span class="hidden text-xs text-dimmed sm:inline">{{ f.where }}</span>
            </label>
          </li>
        </ul>
      </template>
    </template>
    <template v-if="found.length" #footer>
      <div class="flex w-full justify-end">
        <UButton icon="i-lucide-plus" :disabled="!chosen.size" :label="t('dashboard.add.addApps', chosen.size)" @click="addChosen" />
      </div>
    </template>
  </UModal>
</template>
