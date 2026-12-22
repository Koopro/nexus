<script setup lang="ts">
import type { Widget } from '~/composables/useDashboard'
import type { POverview } from '~/composables/plugins'

/** Settings of one tile. Edits a copy; `save` hands the result back. */
const open = defineModel<boolean>('open', { default: false })
const props = defineProps<{ widget: Widget | null; isNew?: boolean }>()
const emit = defineEmits<{ save: [w: Widget] }>()
const { t } = useI18n()
const { nodes } = useNodes()

const w = ref<Widget | null>(null)
watch(
  () => [open.value, props.widget] as const,
  ([o, src]) => {
    if (o && src) w.value = JSON.parse(JSON.stringify(src))
  },
  { immediate: true },
)

const sizeItems = computed(() =>
  w.value ? WIDGET_SIZES[w.value.type].map(([c, r]) => ({ label: `${c} × ${r}`, value: `${c}x${r}` })) : [],
)
const size = computed({
  get: () => (w.value ? `${w.value.w}x${w.value.h}` : ''),
  set: (v: string) => {
    if (!w.value) return
    const [c, r] = v.split('x').map(Number)
    w.value.w = c!
    w.value.h = r!
  },
})
const nodeItems = computed(() => nodes.value.map((n) => ({ label: n.name, value: n.id })))
const wakeApi = useWake()
watch(
  () => open.value && w.value?.type === 'wake',
  (need) => {
    if (need && !wakeApi.data.value) wakeApi.load().catch(() => {})
  },
  { immediate: true },
)
const wakeItems = computed(() => (wakeApi.data.value?.targets ?? []).map((x) => ({ label: x.name, value: x.id })))
// Plugin connections of every machine, read once when that tile is edited.
const pluginItems = ref<{ label: string; value: string }[] | null>(null)
watch(
  () => open.value && w.value?.type === 'plugin',
  async (need) => {
    if (!need) return
    const all = await Promise.all(
      nodes.value.map(async (n) => {
        const data = await api<POverview>(pluginPath(n.id)).catch(() => null)
        return (data?.connections ?? []).map((c) => ({ label: nodes.value.length > 1 ? `${c.name} · ${n.name}` : c.name, value: `${n.id}/${c.id}` }))
      }),
    )
    pluginItems.value = all.flat()
  },
  { immediate: true },
)
const pluginChoice = computed({
  get: () => (w.value?.type === 'plugin' && w.value.connection ? `${w.value.node}/${w.value.connection}` : undefined),
  set: (v: string | undefined) => {
    if (w.value?.type !== 'plugin' || !v) return
    const at = v.lastIndexOf('/')
    w.value.node = v.slice(0, at)
    w.value.connection = v.slice(at + 1)
  },
})
const engineItems = [
  ...Object.entries(SEARCH_ENGINES).map(([value, e]) => ({ label: e.name, value })),
]
const timezones = (() => {
  try {
    return Intl.supportedValuesOf('timeZone')
  } catch {
    return [] as string[]
  }
})()

const valid = computed(() => {
  const x = w.value
  if (!x) return false
  if (x.type === 'app') return !!x.name.trim() && !!x.url.trim()
  if (x.type === 'bookmarks') return x.links.every((l) => l.name.trim() && l.url.trim())
  if (x.type === 'plugin') return !!x.connection
  if (x.type === 'search') return !!x.engine.trim() && (x.engine in SEARCH_ENGINES || x.engine.includes('%s'))
  return true
})

function submit() {
  const x = w.value
  if (!x || !valid.value) return
  if (x.type === 'app') x.url = normalizeUrl(x.url)
  if (x.type === 'bookmarks') x.links = x.links.map((l) => ({ ...l, url: normalizeUrl(l.url) }))
  emit('save', x)
  open.value = false
}
</script>

<template>
  <UModal v-model:open="open" :title="isNew ? t('dashboard.edit.addTitle', { type: w ? t(`dashboard.types.${w.type}.name`) : '' }) : t('dashboard.edit.title')">
    <template #body>
      <form v-if="w" id="widget-form" class="space-y-4" @submit.prevent="submit">
        <template v-if="w.type === 'app'">
          <div class="grid gap-4 sm:grid-cols-2">
            <UFormField :label="t('common.name')" required>
              <UInput v-model="w.name" placeholder="Jellyfin" class="w-full" autofocus />
            </UFormField>
            <UFormField :label="t('dashboard.edit.url')" required>
              <UInput v-model="w.url" placeholder="http://192.168.1.20:8096" class="w-full font-mono" />
            </UFormField>
          </div>
          <UFormField :label="t('dashboard.edit.description')">
            <UInput v-model="w.description" :placeholder="t('dashboard.edit.descriptionPh')" class="w-full" />
          </UFormField>
          <UFormField :label="t('dashboard.edit.icon')">
            <DashboardIconPicker v-model="w.icon" :name="w.name" :url="w.url" />
          </UFormField>
          <USwitch v-model="w.ping" :label="t('dashboard.edit.ping')" :description="t('dashboard.edit.pingHint')" />
        </template>

        <template v-else-if="w.type === 'bookmarks'">
          <UFormField :label="t('dashboard.edit.title')">
            <UInput v-model="w.title" class="w-full" />
          </UFormField>
          <div class="space-y-2">
            <div v-for="(l, i) in w.links" :key="i" class="flex items-center gap-2">
              <AppIcon :icon="l.icon" :name="l.name || '?'" :url="l.url" size="sm" />
              <UInput v-model="l.name" :placeholder="t('common.name')" size="sm" class="w-36" />
              <UInput v-model="l.url" placeholder="https://…" size="sm" class="flex-1 font-mono" />
              <UButton icon="i-lucide-trash-2" size="sm" color="neutral" variant="ghost" :aria-label="t('common.delete')" @click="w.links.splice(i, 1)" />
            </div>
            <UButton icon="i-lucide-plus" size="sm" color="neutral" variant="outline" :label="t('dashboard.edit.addLink')" @click="w.links.push({ name: '', url: '' })" />
          </div>
        </template>

        <template v-else-if="w.type === 'clock'">
          <UFormField :label="t('dashboard.edit.label')" :hint="t('dashboard.edit.labelHint')">
            <UInput v-model="w.label" class="w-full" />
          </UFormField>
          <UFormField :label="t('dashboard.edit.timezone')">
            <USelectMenu v-model="w.timezone" :items="timezones" :placeholder="t('dashboard.edit.localTime')" class="w-full" virtualize />
          </UFormField>
          <USwitch v-model="w.seconds" :label="t('dashboard.edit.seconds')" />
        </template>

        <template v-else-if="w.type === 'wake'">
          <UFormField :label="t('dashboard.edit.label')" :hint="t('dashboard.edit.labelHint')">
            <UInput v-model="w.title" class="w-full" :placeholder="t('wake.widget.title')" />
          </UFormField>
          <UFormField :label="t('wake.widget.devices')" :help="t('wake.widget.devicesHelp')">
            <USelectMenu v-model="w.targets" :items="wakeItems" value-key="value" multiple class="w-full" :placeholder="t('wake.widget.all')" />
          </UFormField>
        </template>

        <template v-else-if="w.type === 'plugin'">
          <UFormField :label="t('dashboard.edit.connection')" required>
            <USelect v-if="!pluginItems || pluginItems.length" v-model="pluginChoice" :items="pluginItems ?? []" :loading="!pluginItems" class="w-full" />
            <p v-else class="text-sm text-muted">{{ t('dashboard.plugin.none') }} <NuxtLink to="/plugins" class="text-primary hover:underline">{{ t('dashboard.plugin.setUp') }}</NuxtLink></p>
          </UFormField>
        </template>

        <template v-else-if="w.type === 'machine'">
          <UFormField :label="t('dashboard.edit.machine')">
            <USelect v-model="w.node" :items="nodeItems" class="w-full" />
          </UFormField>
        </template>

        <template v-else-if="w.type === 'containers'">
          <UFormField :label="t('dashboard.edit.machine')">
            <USelect
              :model-value="w.node ?? ''"
              :items="[{ label: t('dashboard.containers.all'), value: '' }, ...nodeItems]"
              class="w-full"
              @update:model-value="(v) => { if (w && w.type === 'containers') w.node = String(v) || undefined }"
            />
          </UFormField>
        </template>

        <template v-else-if="w.type === 'notes'">
          <UFormField :label="t('dashboard.edit.title')">
            <UInput v-model="w.title" class="w-full" />
          </UFormField>
          <UFormField :label="t('dashboard.edit.text')">
            <UTextarea v-model="w.text" :rows="6" autoresize class="w-full" />
          </UFormField>
        </template>

        <template v-else-if="w.type === 'search'">
          <UFormField :label="t('dashboard.edit.engine')" :hint="t('dashboard.edit.engineHint')">
            <UInputMenu v-model="w.engine" :items="engineItems" value-key="value" create-item class="w-full" @create="(v: string) => { if (w && w.type === 'search') w.engine = v }" />
          </UFormField>
        </template>

        <p v-else-if="w.type === 'health'" class="text-sm text-muted">{{ t('dashboard.types.health.desc') }}</p>

        <UFormField :label="t('dashboard.edit.size')">
          <URadioGroup v-model="size" :items="sizeItems" orientation="horizontal" variant="table" size="sm" />
        </UFormField>
      </form>
    </template>
    <template #footer>
      <div class="flex w-full justify-end gap-2">
        <UButton color="neutral" variant="ghost" :label="t('common.cancel')" @click="open = false" />
        <UButton type="submit" form="widget-form" :disabled="!valid" :label="isNew ? t('common.add') : t('common.save')" />
      </div>
    </template>
  </UModal>
</template>
