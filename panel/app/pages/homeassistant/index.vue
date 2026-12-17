<script setup lang="ts">
import type { HaFound, HaInstance } from '~/composables/homeassistant'
import type { NodeEntry } from '~/composables/types'

const { t } = useI18n()
const ha = useHomeAssistant()

const rows = computed(() =>
  (ha.data.value ?? []).flatMap((r) => (r.data?.instances ?? []).map((i) => ({ node: r.node, ha: i }))),
)
// The same server can be found by several machines; list each address once.
const found = computed(() => {
  const seen = new Set(rows.value.map((r) => r.ha.url))
  const out: { node: NodeEntry; f: HaFound }[] = []
  for (const r of ha.data.value ?? []) {
    for (const f of r.data?.found ?? []) {
      if (seen.has(f.url)) continue
      seen.add(f.url)
      out.push({ node: r.node, f })
    }
  }
  return out
})
const machineErrors = computed(() => (ha.data.value ?? []).filter((r) => r.error))
const showMachine = computed(() => ha.nodes.value.length > 1)

const form = ref<{ node?: string; name?: string; url?: string } | null>(null)
function connectFound(node: NodeEntry, f: HaFound) {
  form.value = { node: node.id, name: f.name, url: f.url }
}
async function done(id: string, node: string) {
  form.value = null
  await ha.refresh()
  await navigateTo(`/homeassistant/${node}/${id}`)
}

function statusLine(i: HaInstance) {
  const parts = [t(`homeassistant.status.${i.status}`)]
  if (i.version) parts.push(i.version)
  return parts.join(' · ')
}
</script>

<template>
  <UDashboardPanel id="homeassistant">
    <template #header>
      <UDashboardNavbar :title="t('homeassistant.title')">
        <template #leading><UDashboardSidebarCollapse /></template>
        <template #right>
          <UButton icon="i-lucide-plus" :label="t('homeassistant.connect')" color="neutral" variant="outline" @click="form = {}" />
        </template>
      </UDashboardNavbar>
    </template>

    <template #body>
      <div class="mx-auto w-full max-w-5xl space-y-6">
        <p class="text-muted">{{ t('homeassistant.intro') }}</p>

        <UAlert
          v-for="r in machineErrors"
          :key="r.node.id"
          color="warning"
          variant="subtle"
          icon="i-lucide-triangle-alert"
          :title="t('homeassistant.machineError', { machine: r.node.name, error: r.error })"
        />

        <div v-if="ha.loading.value" class="grid gap-4 md:grid-cols-2">
          <USkeleton v-for="i in 2" :key="i" class="h-40 rounded-xl" />
        </div>

        <div v-else-if="!rows.length && !found.length" class="rounded-xl border border-dashed border-default px-6 py-14 text-center">
          <UIcon name="i-lucide-house" class="size-6 text-dimmed" />
          <p class="mt-2 font-medium">{{ t('homeassistant.empty.title') }}</p>
          <p class="mx-auto mt-1 max-w-md text-sm text-muted">{{ t('homeassistant.empty.text') }}</p>
          <UButton class="mt-4" icon="i-lucide-plus" :label="t('homeassistant.connect')" @click="form = {}" />
        </div>

        <div v-if="rows.length" class="grid gap-4 md:grid-cols-2">
          <NuxtLink
            v-for="r in rows"
            :key="`${r.node.id}/${r.ha.id}`"
            :to="`/homeassistant/${r.node.id}/${r.ha.id}`"
            class="group flex flex-col gap-4 rounded-xl border border-default p-5 transition hover:border-accented hover:bg-elevated/30"
          >
            <div class="flex items-start gap-3">
              <span class="flex size-10 shrink-0 items-center justify-center rounded-lg bg-elevated">
                <UIcon name="i-lucide-house" class="size-5 text-muted" />
              </span>
              <div class="min-w-0 flex-1">
                <p class="truncate font-medium group-hover:text-primary">{{ r.ha.location_name || r.ha.name }}</p>
                <p class="flex items-center gap-2 text-sm text-muted">
                  <StatusDot :status="haDot(r.ha)" :label="t(`homeassistant.status.${r.ha.status}`)" />
                  <span class="truncate">{{ statusLine(r.ha) }}</span>
                </p>
              </div>
              <UBadge color="neutral" variant="subtle" size="sm" :label="t(`homeassistant.source.${r.ha.source}`)" />
            </div>

            <div class="flex flex-wrap items-center gap-2 text-sm">
              <UBadge
                v-if="r.ha.update_available && r.ha.latest_version"
                color="warning"
                variant="subtle"
                icon="i-lucide-arrow-up-circle"
                :label="t('homeassistant.updateTo', { version: r.ha.latest_version })"
              />
              <UBadge v-else-if="r.ha.status === 'online' && r.ha.version" color="neutral" variant="subtle" icon="i-lucide-check" :label="t('homeassistant.upToDate')" />
              <UBadge
                v-if="r.ha.updates.filter((u) => u.entity_id !== 'update.home_assistant_core_update').length"
                color="neutral"
                variant="subtle"
                :label="t('homeassistant.updatesCount', r.ha.updates.filter((u) => u.entity_id !== 'update.home_assistant_core_update').length)"
              />
              <span v-if="!r.ha.has_token" class="text-muted">{{ t('homeassistant.noToken') }}</span>
              <span v-else-if="r.ha.error" class="truncate text-error">{{ r.ha.error }}</span>
            </div>

            <p v-if="showMachine" class="text-xs text-dimmed">{{ t('homeassistant.on', { machine: r.node.name }) }}</p>
          </NuxtLink>
        </div>

        <section v-if="found.length">
          <h2 class="font-medium">{{ t('homeassistant.found.title') }}</h2>
          <p class="text-sm text-muted">{{ t('homeassistant.found.text') }}</p>
          <ul class="mt-3 divide-y divide-default rounded-xl border border-default">
            <li v-for="x in found" :key="x.f.url" class="flex items-center gap-3 px-4 py-3">
              <UIcon name="i-lucide-house" class="size-4 text-muted" />
              <div class="min-w-0 flex-1">
                <p class="truncate font-medium">{{ x.f.name }}</p>
                <p class="truncate font-mono text-xs text-muted">{{ x.f.url }}</p>
              </div>
              <UButton size="sm" color="neutral" variant="ghost" icon="i-lucide-external-link" :to="x.f.url" target="_blank" :aria-label="t('homeassistant.open')" />
              <UButton size="sm" color="neutral" variant="outline" :label="t('homeassistant.connectShort')" @click="connectFound(x.node, x.f)" />
            </li>
          </ul>
        </section>
      </div>

      <UModal :open="!!form" :title="t('homeassistant.connect')" @update:open="(o) => { if (!o) form = null }">
        <template #body>
          <HaConnect v-if="form" :node="form.node" :initial-name="form.name" :initial-url="form.url" @done="done" @cancel="form = null" />
        </template>
      </UModal>
    </template>
  </UDashboardPanel>
</template>
