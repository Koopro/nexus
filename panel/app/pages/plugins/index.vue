<script setup lang="ts">
import type { PCatalogEntry, PPackage, PSigned, PSource } from '~/composables/plugins'
import type { NodeEntry } from '~/composables/types'

const { t } = useI18n()
const toast = useToast()
const { can } = useMe()
const plugins = usePlugins()

const all = computed(() => plugins.data.value ?? [])
const showMachine = computed(() => plugins.nodes.value.length > 1)
const connections = computed(() =>
  all.value.flatMap((r) =>
    (r.data?.connections ?? []).map((c) => ({ node: r.node, c, pkg: r.data!.packages.find((p) => p.id === c.package) })),
  ),
)
const installed = computed(() => all.value.flatMap((r) => (r.data?.packages ?? []).map((p) => ({ node: r.node, p }))))
// Shipped with Nexus, plus the signed ones of the latest release (admins; the hub fetches them).
const more = ref<PSigned | null>(null)
const moreError = ref<string | null>(null)
watch(
  () => can('admin'),
  async (yes) => {
    if (!yes || more.value) return
    try {
      more.value = await api<PSigned>('/api/plugin-catalog')
    } catch (e) {
      moreError.value = apiError(e)
    }
  },
  { immediate: true },
)
const shipped = computed<PCatalogEntry[]>(() => all.value.find((r) => r.data)?.data?.catalog ?? [])
const extra = computed(() => (more.value?.packages ?? []).filter((e) => !shipped.value.some((s) => s.id === e.id)))
const catalog = computed(() => [...shipped.value, ...extra.value])
function officialSource(id: string): PSource {
  return extra.value.some((e) => e.id === id) ? { official: id, signed: more.value!.signed } : { official: id }
}
/** The version an installed plugin can go to: the machine knows its own, the release the others. */
function updateOf(p: PPackage) {
  if (p.update || p.source !== 'official') return p.update
  const e = extra.value.find((x) => x.id === p.id)
  return e && e.version !== p.version ? e.version : null
}
const errors = computed(() => all.value.filter((r) => r.error))

// Install / update / connect, one dialog at a time.
type Flow =
  | { step: 'review'; node: string; source: PSource; connectAfter: boolean }
  | { step: 'connect'; node: string; pkg: PPackage }
  | { step: 'manage'; node: string; pkg: PPackage }
const flow = ref<Flow | null>(null)
const machine = ref('local')
const machineItems = computed(() => plugins.nodes.value.map((n: NodeEntry) => ({ label: n.name, value: n.id })))

function packageOn(node: string, id: string) {
  return all.value.find((r) => r.node.id === node)?.data?.packages.find((p) => p.id === id)
}

function add(entry: PCatalogEntry) {
  const pkg = packageOn(machine.value, entry.id)
  flow.value = pkg && !updateOf(pkg) ? { step: 'connect', node: machine.value, pkg } : { step: 'review', node: machine.value, source: officialSource(entry.id), connectAfter: !pkg }
}

async function reviewed(id: string) {
  const f = flow.value
  await plugins.refresh()
  const pkg = f ? packageOn(f.node, id) : undefined
  flow.value = f && f.step === 'review' && f.connectAfter && pkg ? { step: 'connect', node: f.node, pkg } : null
}

async function connected(id: string, node: string) {
  flow.value = null
  await plugins.refresh()
  await navigateTo(`/plugins/${node}/${id}`)
}

// Uploading a package file (admins).
const fileInput = ref<HTMLInputElement | null>(null)
async function pickFile(e: Event) {
  const f = (e.target as HTMLInputElement).files?.[0]
  ;(e.target as HTMLInputElement).value = ''
  if (!f) return
  if (f.size > 128 * 1024) {
    toast.add({ title: t('plugins.tooLarge'), color: 'error' })
    return
  }
  flow.value = { step: 'review', node: machine.value, source: { text: await f.text() }, connectAfter: true }
}

// Managing an installed package.
const off = ref<Set<string>>(new Set())
const adminOnly = ref<Set<string>>(new Set())
const saving = ref(false)
function manage(node: string, pkg: PPackage) {
  off.value = new Set(pkg.disabled ?? [])
  adminOnly.value = new Set(pkg.admin_only ?? [])
  flow.value = { step: 'manage', node, pkg }
}
function flip(which: 'off' | 'adminOnly', id: string, on: boolean) {
  const set = which === 'off' ? off : adminOnly
  const s = new Set(set.value)
  if (on) s.add(id)
  else s.delete(id)
  set.value = s
}
async function saveManage() {
  const f = flow.value
  if (f?.step !== 'manage') return
  saving.value = true
  try {
    await api(pluginPath(f.node, `packages/${encodeURIComponent(f.pkg.id)}`), { method: 'PUT', body: { disabled: [...off.value], admin_only: [...adminOnly.value] } })
    flow.value = null
    await plugins.refresh()
  } catch (e) {
    toast.add({ title: t('plugins.saveFailed'), description: apiError(e), color: 'error' })
  } finally {
    saving.value = false
  }
}
async function uninstall(node: string, pkg: PPackage) {
  if (!confirm(t('plugins.uninstallConfirm', { name: pkg.name }))) return
  try {
    await api(pluginPath(node, `packages/${encodeURIComponent(pkg.id)}`), { method: 'DELETE' })
    flow.value = null
    await plugins.refresh()
  } catch (e) {
    toast.add({ title: t('plugins.saveFailed'), description: apiError(e), color: 'error' })
  }
}

const flowTitle = computed(() => {
  const f = flow.value
  if (!f) return ''
  if (f.step === 'review') return t('plugins.review.title')
  if (f.step === 'connect') return t('plugins.connect.title', { name: f.pkg.name })
  return f.pkg.name
})
</script>

<template>
  <UDashboardPanel id="plugins">
    <template #header>
      <UDashboardNavbar :title="t('plugins.title')">
        <template #leading><UDashboardSidebarCollapse /></template>
        <template v-if="can('admin')" #right>
          <UButton icon="i-lucide-upload" :label="t('plugins.upload')" color="neutral" variant="outline" @click="fileInput?.click()" />
          <input ref="fileInput" type="file" accept=".json,application/json" class="hidden" @change="pickFile" >
        </template>
      </UDashboardNavbar>
    </template>

    <template #body>
      <div class="mx-auto w-full max-w-5xl space-y-8">
        <p class="text-muted">{{ t('plugins.intro') }}</p>

        <UAlert v-for="r in errors" :key="r.node.id" color="warning" variant="subtle" icon="i-lucide-triangle-alert" :title="t('plugins.machineError', { machine: r.node.name, error: r.error })" />

        <div v-if="plugins.loading.value" class="grid gap-4 md:grid-cols-2">
          <USkeleton v-for="i in 2" :key="i" class="h-28 rounded-xl" />
        </div>

        <section v-else-if="connections.length" class="grid gap-4 md:grid-cols-2">
          <NuxtLink
            v-for="x in connections"
            :key="x.node.id + x.c.id"
            :to="`/plugins/${x.node.id}/${x.c.id}`"
            class="flex items-start gap-3 rounded-xl border border-default p-4 hover:bg-elevated/50"
          >
            <UIcon :name="picon(x.pkg?.icon)" class="mt-0.5 size-6 shrink-0 text-muted" />
            <div class="min-w-0 flex-1">
              <p class="font-semibold">{{ x.c.name }}</p>
              <p class="truncate text-sm text-muted">{{ x.pkg?.name ?? x.c.package }} · {{ x.c.url }}</p>
              <p v-if="showMachine" class="text-xs text-dimmed">{{ t('plugins.via', { machine: x.node.name }) }}</p>
            </div>
            <UBadge v-if="x.c.readonly" color="neutral" variant="subtle" :label="t('plugins.readonly')" />
          </NuxtLink>
        </section>

        <section>
          <div class="mb-3 flex flex-wrap items-center justify-between gap-2">
            <h2 class="font-semibold">{{ connections.length ? t('plugins.addMore') : t('plugins.available') }}</h2>
            <USelect v-if="can('admin') && machineItems.length > 1" v-model="machine" :items="machineItems" size="sm" class="w-48" />
          </div>
          <div class="grid gap-4 md:grid-cols-2">
            <div v-for="e in catalog" :key="e.id" class="flex items-start gap-3 rounded-xl border border-default p-4">
              <UIcon :name="picon(e.icon)" class="mt-0.5 size-6 shrink-0 text-muted" />
              <div class="min-w-0 flex-1">
                <p class="font-semibold">{{ e.name }} <span class="text-sm font-normal text-muted">{{ e.version }}</span></p>
                <p class="text-sm text-muted">{{ ptext(e.description) }}</p>
              </div>
              <UButton v-if="can('admin')" size="sm" icon="i-lucide-plus" :label="t('plugins.connectApp')" @click="add(e)" />
            </div>
          </div>
          <p v-if="moreError" class="mt-2 text-sm text-muted">{{ t('plugins.moreFailed', { error: moreError }) }}</p>
          <p v-if="!can('admin')" class="mt-2 text-sm text-muted">{{ t('plugins.adminsOnly') }}</p>
        </section>

        <section v-if="installed.length">
          <h2 class="mb-3 font-semibold">{{ t('plugins.installed') }}</h2>
          <ul class="divide-y divide-default rounded-xl border border-default">
            <li v-for="x in installed" :key="x.node.id + x.p.id" class="flex flex-wrap items-center gap-3 px-4 py-3">
              <UIcon :name="picon(x.p.icon)" class="size-5 text-muted" />
              <div class="min-w-0 flex-1">
                <p class="font-medium">
                  {{ x.p.name ?? x.p.id }} <span class="text-sm font-normal text-muted">{{ x.p.version }}</span>
                  <UBadge v-if="x.p.source === 'file'" class="ms-1" size="sm" color="warning" variant="subtle" :label="t('plugins.unchecked')" />
                </p>
                <p v-if="showMachine" class="text-xs text-dimmed">{{ x.node.name }}</p>
                <p v-if="x.p.broken" class="text-sm text-error">{{ t('plugins.broken') }}</p>
              </div>
              <UButton
                v-if="updateOf(x.p) && can('admin')"
                size="sm"
                icon="i-lucide-arrow-up-circle"
                :label="t('plugins.updateTo', { v: updateOf(x.p) })"
                @click="flow = { step: 'review', node: x.node.id, source: officialSource(x.p.id), connectAfter: false }"
              />
              <UButton v-if="can('admin') && !x.p.broken" size="sm" color="neutral" variant="ghost" icon="i-lucide-settings-2" :label="t('plugins.manage')" @click="manage(x.node.id, x.p)" />
              <UButton v-if="can('admin') && x.p.broken" size="sm" color="error" variant="ghost" icon="i-lucide-trash-2" :label="t('plugins.uninstall')" @click="uninstall(x.node.id, x.p)" />
            </li>
          </ul>
        </section>
      </div>

      <UModal :open="!!flow" :title="flowTitle" :ui="{ content: 'sm:max-w-2xl' }" @update:open="(o: boolean) => { if (!o) flow = null }">
        <template #body>
          <PluginReview v-if="flow?.step === 'review'" :node="flow.node" :source="flow.source" @done="reviewed" @cancel="flow = null" />
          <PluginConnect v-else-if="flow?.step === 'connect'" :node="flow.node" :pkg="flow.pkg" @done="connected" @cancel="flow = null" />
          <div v-else-if="flow?.step === 'manage'" class="space-y-4">
            <p class="text-sm text-muted">{{ t('plugins.manageText') }}</p>
            <ul class="divide-y divide-default rounded-xl border border-default">
              <li v-for="(a, id) in flow.pkg.actions" :key="id" class="flex flex-wrap items-center gap-3 px-3 py-2">
                <USwitch :model-value="!off.has(String(id))" @update:model-value="(v: boolean) => flip('off', String(id), !v)" />
                <span class="flex-1 text-sm">{{ ptext(a.label) }}</span>
                <UCheckbox
                  v-if="a.package_risk === 'change'"
                  :model-value="adminOnly.has(String(id))"
                  :label="t('plugins.adminOnly')"
                  @update:model-value="(v: boolean | 'indeterminate') => flip('adminOnly', String(id), v === true)"
                />
                <UBadge v-else color="warning" variant="subtle" :label="t('plugins.risk.admin')" />
              </li>
              <li v-for="(f, id) in flow.pkg.forms" :key="id" class="flex items-center gap-3 px-3 py-2">
                <USwitch :model-value="!off.has(String(id))" @update:model-value="(v: boolean) => flip('off', String(id), !v)" />
                <span class="flex-1 text-sm">{{ ptext(f.title) }}</span>
                <UBadge color="warning" variant="subtle" :label="t('plugins.risk.admin')" />
              </li>
            </ul>
            <div class="flex flex-wrap gap-2">
              <UButton :loading="saving" :label="t('common.save')" @click="saveManage" />
              <UButton color="neutral" variant="ghost" :label="t('common.cancel')" @click="flow = null" />
              <UButton class="ms-auto" color="error" variant="ghost" icon="i-lucide-trash-2" :label="t('plugins.uninstall')" @click="uninstall(flow.node, flow.pkg)" />
            </div>
          </div>
        </template>
      </UModal>
    </template>
  </UDashboardPanel>
</template>
