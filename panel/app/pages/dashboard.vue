<script setup lang="ts">
import Sortable from 'sortablejs'
import type { AppWidget, DashboardDoc, Widget, WidgetType } from '~/composables/useDashboard'

const { t } = useI18n()
const { can } = useMe()
const toast = useToast()
const { doc, load, save } = useDashboard()
const { attention: backupAttention } = useBackups()

const loadError = ref<string | null>(null)
onMounted(async () => {
  if (doc.value) return
  try {
    await load()
  } catch (e) {
    loadError.value = apiError(e)
  }
})

// Editing works on a copy; Done saves it, Cancel drops it.
const draft = ref<DashboardDoc | null>(null)
const editing = computed(() => !!draft.value)
const board = computed(() => draft.value ?? doc.value)
const widgets = computed(() => board.value?.widgets ?? [])

function startEditing() {
  if (doc.value) draft.value = JSON.parse(JSON.stringify(doc.value))
}
const saving = ref(false)
async function finish() {
  if (!draft.value) return
  saving.value = true
  try {
    await save(draft.value)
    draft.value = null
  } catch (e) {
    toast.add({ title: t('dashboard.saveFailed'), description: apiError(e), color: 'error' })
  } finally {
    saving.value = false
  }
}
defineShortcuts({ escape: () => editing.value && !editOpen.value && !addOpen.value && !homepageOpen.value && (draft.value = null) })

// Drag to reorder. Sortable moves DOM nodes itself; put them back and let Vue re-render from the array.
const grid = useTemplateRef<HTMLElement>('grid')
let sortable: Sortable | null = null
watch([editing, grid], ([on, el]) => {
  sortable?.destroy()
  sortable = null
  if (!on || !el) return
  sortable = Sortable.create(el, {
    animation: 180,
    draggable: '[data-widget]',
    filter: '[data-no-drag]',
    preventOnFilter: false,
    ghostClass: 'opacity-30',
    onEnd(e) {
      const { oldDraggableIndex: from, newDraggableIndex: to, item, from: parent } = e
      if (from == null || to == null || from === to || !draft.value) return
      parent.removeChild(item)
      parent.insertBefore(item, parent.children[from] ?? null)
      const list = [...draft.value.widgets]
      const [moved] = list.splice(from, 1)
      list.splice(to, 0, moved!)
      draft.value.widgets = list
    },
  })
})
onBeforeUnmount(() => sortable?.destroy())

// Tile settings
const editOpen = ref(false)
const editTarget = ref<{ widget: Widget; isNew: boolean } | null>(null)
function openEditor(w: Widget, isNew = false) {
  editTarget.value = { widget: w, isNew }
  editOpen.value = true
}
function onSaved(w: Widget) {
  if (!draft.value) return
  const i = draft.value.widgets.findIndex((x) => x.id === w.id)
  if (i >= 0) draft.value.widgets.splice(i, 1, w)
  else draft.value.widgets.push(w)
}
function remove(w: Widget) {
  if (draft.value) draft.value.widgets = draft.value.widgets.filter((x) => x.id !== w.id)
}
function cycleSize(w: Widget) {
  const sizes = WIDGET_SIZES[w.type]
  const i = sizes.findIndex(([c, r]) => c === w.w && r === w.h)
  const [c, r] = sizes[(i + 1) % sizes.length]!
  w.w = c
  w.h = r
}

// Catalog
const addOpen = ref(false)
const homepageOpen = ref(false)
watch(editing, (value) => { if (!value) homepageOpen.value = false })
function addType(type: WidgetType) {
  const w = newWidget(type)
  // Widgets without settings go straight on the board.
  if (type === 'health') draft.value?.widgets.push(w)
  else openEditor(w, true)
}
function addApps(apps: Partial<AppWidget>[]) {
  for (const a of apps) draft.value?.widgets.push(newWidget('app', a))
}

const appUrls = computed(() => widgets.value.filter((w): w is AppWidget => w.type === 'app').map((w) => w.url))
const status = useAppStatus(() =>
  (doc.value?.widgets ?? []).filter((w): w is AppWidget => w.type === 'app' && !!w.ping && !!w.url).map((w) => w.url),
)

const greeting = computed(() => {
  const h = new Date().getHours()
  return t(h < 5 ? 'dashboard.greet.night' : h < 11 ? 'dashboard.greet.morning' : h < 18 ? 'dashboard.greet.day' : 'dashboard.greet.evening')
})
</script>

<template>
  <UDashboardPanel id="dashboard">
    <template #header>
      <UDashboardNavbar :title="board?.title || t('nav.dashboard')">
        <template #leading><UDashboardSidebarCollapse /></template>
        <template #right>
          <template v-if="editing">
            <UButton icon="i-lucide-plus" :label="t('dashboard.addWidget')" color="neutral" variant="outline" size="sm" @click="addOpen = true" />
            <UButton :label="t('common.cancel')" color="neutral" variant="ghost" size="sm" @click="draft = null" />
            <UButton icon="i-lucide-check" :label="t('common.done')" size="sm" :loading="saving" @click="finish" />
          </template>
          <UButton v-else-if="doc" icon="i-lucide-pencil" :label="t('dashboard.customize')" color="neutral" variant="ghost" size="sm" @click="startEditing" />
        </template>
      </UDashboardNavbar>
    </template>

    <template #body>
      <div class="mx-auto w-full max-w-7xl py-2">
        <UButton v-if="backupAttention" class="mb-3" to="/backups" color="warning" variant="subtle" icon="i-lucide-archive" :label="t('backups.freshness.attention', backupAttention)" />
        <UAlert v-if="loadError" color="error" variant="subtle" icon="i-lucide-circle-alert" :title="t('dashboard.loadFailed')" :description="loadError" />
        <div v-else-if="!board" class="nx-board">
          <USkeleton v-for="i in 6" :key="i" class="rounded-xl" style="--w: 2; --h: 1" />
        </div>
        <template v-else>
          <div class="mb-5 flex flex-wrap items-end justify-between gap-4">
            <div>
              <h2 class="text-2xl font-semibold tracking-tight">{{ greeting }}</h2>
              <p v-if="editing" class="mt-1 text-sm text-muted">{{ t('dashboard.editHint') }}</p>
            </div>
            <UButton v-if="editing && can('operator')" icon="i-lucide-import" color="neutral" variant="outline" size="sm" :label="t('homepageImport.title')" @click="homepageOpen = true" />
          </div>

          <div ref="grid" class="nx-board" :class="editing ? 'nx-board-editing' : ''">
            <div
              v-for="w in widgets"
              :key="w.id"
              data-widget
              class="group relative min-w-0 overflow-hidden rounded-xl border bg-default transition-[border-color,box-shadow]"
              :class="[
                editing ? 'cursor-grab border-dashed border-accented active:cursor-grabbing' : 'border-default',
                !editing && (w.type === 'app' || w.type === 'machine' || w.type === 'plugin') ? 'nx-lift hover:border-accented hover:shadow-md' : '',
              ]"
              :style="{ '--w': w.w, '--h': w.h }"
            >
              <DashboardWidgetApp v-if="w.type === 'app'" :widget="w" :status="status[w.url]" :editing="editing" />
              <DashboardWidgetBookmarks v-else-if="w.type === 'bookmarks'" :widget="w" :editing="editing" />
              <DashboardWidgetClock v-else-if="w.type === 'clock'" :widget="w" />
              <DashboardWidgetHealth v-else-if="w.type === 'health'" :widget="w" :editing="editing" />
              <DashboardWidgetMachine v-else-if="w.type === 'machine'" :widget="w" :editing="editing" />
              <DashboardWidgetContainers v-else-if="w.type === 'containers'" :widget="w" :editing="editing" />
              <DashboardWidgetNotes v-else-if="w.type === 'notes'" :widget="w" />
              <DashboardWidgetSearch v-else-if="w.type === 'search'" :widget="w" :editing="editing" />
              <DashboardWidgetWake v-else-if="w.type === 'wake'" :widget="w" :editing="editing" />
              <DashboardWidgetPlugin v-else-if="w.type === 'plugin'" :widget="w" :editing="editing" />

              <div v-if="editing" data-no-drag class="nx-reveal absolute top-1.5 right-1.5 z-10 flex gap-0.5 rounded-lg bg-default/90 p-0.5 shadow-sm ring ring-default backdrop-blur">
                <UTooltip :text="t('dashboard.resize')">
                  <UButton icon="i-lucide-scaling" size="xs" color="neutral" variant="ghost" :aria-label="t('dashboard.resize')" @click="cycleSize(w)" />
                </UTooltip>
                <UTooltip v-if="w.type !== 'health'" :text="t('common.edit')">
                  <UButton icon="i-lucide-settings-2" size="xs" color="neutral" variant="ghost" :aria-label="t('common.edit')" @click="openEditor(w)" />
                </UTooltip>
                <UTooltip :text="t('common.delete')">
                  <UButton icon="i-lucide-trash-2" size="xs" color="error" variant="ghost" :aria-label="t('common.delete')" @click="remove(w)" />
                </UTooltip>
              </div>
            </div>
          </div>

          <div v-if="!widgets.length" class="flex flex-col items-center rounded-xl border border-dashed border-default py-16 text-center">
            <UIcon name="i-lucide-layout-dashboard" class="size-6 text-dimmed" />
            <p class="mt-2 font-medium">{{ t('dashboard.empty') }}</p>
            <p class="text-sm text-muted">{{ t('dashboard.emptyHint') }}</p>
            <UButton class="mt-4" icon="i-lucide-plus" :label="t('dashboard.addWidget')" @click="editing || startEditing(); addOpen = true" />
          </div>
          <button
            v-else-if="editing"
            type="button"
            class="mt-4 flex w-full items-center justify-center gap-2 rounded-xl border border-dashed border-default py-4 text-sm text-muted transition hover:border-accented hover:text-default"
            @click="addOpen = true"
          >
            <UIcon name="i-lucide-plus" class="size-4" />{{ t('dashboard.addWidget') }}
          </button>
        </template>
      </div>

      <DashboardHomepageImport v-if="editing && can('operator')" v-model:open="homepageOpen" :existing-urls="appUrls" @apps="addApps" />
      <DashboardAddWidget v-model:open="addOpen" :existing-urls="appUrls" @pick="addType" @apps="addApps" />
      <DashboardEditWidget v-model:open="editOpen" :widget="editTarget?.widget ?? null" :is-new="editTarget?.isNew" @save="onSaved" />
    </template>
  </UDashboardPanel>
</template>
