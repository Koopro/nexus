<script setup lang="ts">
const { list, issues } = useFleet()
const { nodes } = useNodes()
const { t } = useI18n()
const { simple } = useSimple()

const online = computed(() => list.value.filter((s) => s.system && !s.error).length)
const loading = computed(() => list.value.some((s) => s.loading))
const headline = computed(() => {
  if (!nodes.value.length || loading.value) return t('overview.checking')
  const errs = issues.value.filter((i) => i.level === 'error').length
  if (errs) return t('overview.problems', errs)
  if (issues.value.length) return t('overview.watch', issues.value.length)
  return t('overview.allGood')
})
// The headline counts only problems; say so when warnings sit below it too, so the list never surprises.
const warnings = computed(() => issues.value.filter((i) => i.level === 'warning').length)
const tone = computed(() =>
  loading.value ? 'loading' : issues.value.some((i) => i.level === 'error') ? 'error' : issues.value.length ? 'warning' : 'ok',
)
const runningTotal = computed(() => list.value.reduce((a, s) => a + (s.containers?.filter((c) => c.state === 'running').length ?? 0), 0))
const issueCount = (id: string) => issues.value.filter((i) => i.node === id).length
</script>

<template>
  <UDashboardPanel id="overview">
    <template #header>
      <UDashboardNavbar :title="t('nav.overview')">
        <template #leading><UDashboardSidebarCollapse /></template>
      </UDashboardNavbar>
    </template>

    <template #body>
      <div class="mx-auto w-full max-w-6xl space-y-8 py-2">
        <SetupChecklist />
        <section>
          <div class="flex items-center gap-2.5">
            <StatusDot :status="tone" :live="true" />
            <h2 class="text-2xl font-semibold tracking-tight text-balance">{{ headline }}</h2>
          </div>
          <p class="mt-1 text-muted">
            {{ t('overview.online', { online, total: nodes.length }) }}
            <template v-if="!simple"> · {{ t('overview.running', { n: runningTotal }, runningTotal) }}</template>
            <template v-if="tone === 'error' && warnings"> · {{ t('overview.warnings', warnings) }}</template>
          </p>

          <ul v-if="issues.length" class="mt-5 divide-y divide-default overflow-hidden rounded-xl border border-default">
            <li v-for="(i, k) in issues" :key="k">
              <NuxtLink
                :to="i.to"
                class="group flex items-center gap-3 px-4 py-3 transition-colors hover:bg-elevated/50 focus-visible:bg-elevated/50 focus-visible:outline-none"
              >
                <UIcon
                  :name="i.level === 'error' ? 'i-lucide-octagon-alert' : 'i-lucide-triangle-alert'"
                  class="size-4 shrink-0"
                  :class="i.level === 'error' ? 'text-error' : 'text-warning'"
                />
                <span class="min-w-0 flex-1 text-sm">
                  <span class="block truncate">
                    {{ i.title }}
                    <span class="text-muted"> {{ t('overview.on', { name: i.nodeName }) }}</span>
                  </span>
                  <span v-if="simple" class="mt-0.5 block text-muted">{{ i.help }}</span>
                </span>
                <span class="flex shrink-0 items-center gap-1 text-xs text-muted transition-colors group-hover:text-default">
                  <span class="max-sm:sr-only">{{ i.action }}</span>
                  <UIcon name="i-lucide-arrow-right" class="size-3.5 transition-transform group-hover:translate-x-0.5" />
                </span>
              </NuxtLink>
            </li>
          </ul>
        </section>

        <NuxtLink v-if="simple" to="/apps" class="group flex items-center gap-4 rounded-xl border border-default p-5 transition-colors hover:bg-elevated/50">
          <UIcon name="i-lucide-shapes" class="size-6 shrink-0 text-muted" />
          <span class="flex-1">
            <span class="block font-medium">{{ t('apps.title') }}</span>
            <span class="block text-sm text-muted">{{ t('apps.teaser') }}</span>
          </span>
          <UIcon name="i-lucide-arrow-right" class="size-4 text-muted transition-transform group-hover:translate-x-0.5" />
        </NuxtLink>

        <section>
          <div class="mb-3 flex items-center justify-between">
            <h2 class="text-sm font-medium text-muted">{{ t('nav.machines') }}</h2>
            <UButton to="/settings" icon="i-lucide-plus" :label="t('overview.addMachine')" color="neutral" variant="ghost" size="sm" />
          </div>
          <div class="grid grid-cols-1 gap-4 md:grid-cols-2 xl:grid-cols-3">
            <MachineCard v-for="s in list" :key="s.node.id" :state="s" :issue-count="issueCount(s.node.id)" />
            <NuxtLink
              v-if="nodes.length < 3 && !simple"
              to="/settings"
              class="flex min-h-40 flex-col items-center justify-center gap-2 rounded-xl border border-dashed border-default p-5 text-center text-sm text-muted transition hover:border-accented hover:text-default"
            >
              <UIcon name="i-lucide-plus" class="size-5" />
              <span class="font-medium">{{ t('overview.addPi') }}</span>
              <span class="max-w-60 text-xs text-dimmed">{{ t('overview.addPiHint') }}</span>
            </NuxtLink>
          </div>
        </section>
      </div>
    </template>
  </UDashboardPanel>
</template>
