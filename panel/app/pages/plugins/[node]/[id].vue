<script setup lang="ts">
import type { PBlock, POverview } from '~/composables/plugins'

const { t } = useI18n()
const route = useRoute()
const router = useRouter()
const toast = useToast()
const { can } = useMe()
const node = computed(() => String(route.params.node))
const id = computed(() => String(route.params.id))

const overview = ref<POverview | null>(null)
const loadError = ref<string | null>(null)
async function loadOverview() {
  try {
    overview.value = await api<POverview>(pluginPath(node.value))
    loadError.value = null
  } catch (e) {
    loadError.value = apiError(e)
  }
}
const conn = computed(() => overview.value?.connections.find((c) => c.id === id.value) ?? null)
const pkg = computed(() => (conn.value ? overview.value?.packages.find((p) => p.id === conn.value!.package) ?? null : null))

const tabs = computed(() => (pkg.value?.pages ?? []).map((p) => ({ label: ptext(p.title), value: p.id })))
const tab = computed({
  get: () => (typeof route.query.tab === 'string' ? route.query.tab : (pkg.value?.pages[0]?.id ?? '')),
  set: (v) => router.replace({ query: { ...route.query, tab: v } }),
})

// The page's data is fetched while it is open: every 15 s, nothing in the background.
const page = usePolling(async () => {
  if (!overview.value) await loadOverview()
  if (!conn.value || !tab.value) return null
  return api<{ blocks: PBlock[] }>(pluginPath(node.value, `connections/${encodeURIComponent(id.value)}/pages/${encodeURIComponent(tab.value)}`))
}, 15000)
watch(tab, () => page.refresh())

const form = ref<string | null>(null)
const editing = ref(false)
async function edited() {
  editing.value = false
  await loadOverview()
  page.refresh()
}
async function remove() {
  if (!conn.value || !confirm(t('plugins.page.removeConfirm', { name: conn.value.name }))) return
  try {
    await api(pluginPath(node.value, `connections/${encodeURIComponent(id.value)}`), { method: 'DELETE' })
    await navigateTo('/plugins')
  } catch (e) {
    toast.add({ title: t('plugins.saveFailed'), description: apiError(e), color: 'error' })
  }
}
</script>

<template>
  <UDashboardPanel id="plugin">
    <template #header>
      <UDashboardNavbar :title="conn?.name ?? t('plugins.title')">
        <template #leading>
          <UButton icon="i-lucide-arrow-left" color="neutral" variant="ghost" to="/plugins" :aria-label="t('common.back')" />
        </template>
        <template v-if="can('admin') && conn && pkg" #right>
          <UButton icon="i-lucide-settings" color="neutral" variant="outline" :label="t('plugins.page.connection')" @click="editing = true" />
        </template>
      </UDashboardNavbar>
      <UDashboardToolbar v-if="tabs.length > 1">
        <UTabs v-model="tab" :items="tabs" :content="false" variant="link" />
      </UDashboardToolbar>
    </template>

    <template #body>
      <div class="mx-auto w-full max-w-5xl space-y-6">
        <UAlert v-if="loadError" color="error" variant="subtle" icon="i-lucide-circle-alert" :description="loadError" />
        <UAlert v-else-if="overview && !conn" color="warning" variant="subtle" :title="t('plugins.page.gone')" />
        <UAlert v-else-if="overview && !pkg?.pages" color="error" variant="subtle" :title="t('plugins.broken')" />

        <UAlert
          v-if="conn?.readonly"
          color="neutral"
          variant="subtle"
          icon="i-lucide-eye"
          :title="t('plugins.page.readonly')"
          :description="can('admin') ? t('plugins.page.readonlyAdmin') : undefined"
        />

        <p v-if="conn && pkg" class="text-sm text-muted">
          {{ pkg.name }} {{ pkg.version }} · <span class="font-mono">{{ conn.url }}</span>
        </p>

        <USkeleton v-if="page.loading.value" class="h-48 rounded-xl" />
        <UAlert v-else-if="page.error.value" color="warning" variant="subtle" icon="i-lucide-triangle-alert" :title="t('plugins.blockFailed')" :description="page.error.value" />
        <PluginBlocks v-else-if="page.data.value && conn && pkg" :node="node" :conn="conn" :pkg="pkg" :blocks="page.data.value.blocks" @done="page.refresh()" @form="(f) => (form = f)" />
      </div>

      <PluginForm v-if="form" :node="node" :conn="id" :form="form" @close="form = null; page.refresh()" />

      <UModal v-model:open="editing" :title="t('plugins.page.connection')">
        <template #body>
          <div v-if="conn && pkg" class="space-y-6">
            <PluginConnect :node="node" :pkg="pkg" :conn="conn" @done="edited" @cancel="editing = false" />
            <USeparator />
            <UButton color="error" variant="ghost" icon="i-lucide-unplug" :label="t('plugins.page.remove')" @click="remove" />
          </div>
        </template>
      </UModal>
    </template>
  </UDashboardPanel>
</template>
