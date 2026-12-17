<script setup lang="ts">
const { list, issues } = useFleet()
const { nodes } = useNodes()

const online = computed(() => list.value.filter((s) => s.system && !s.error).length)
const loading = computed(() => list.value.some((s) => s.loading))
const headline = computed(() => {
  if (!nodes.value.length || loading.value) return 'Checking your machines…'
  const errs = issues.value.filter((i) => i.level === 'error').length
  if (errs) return `${errs} ${errs === 1 ? 'problem needs' : 'problems need'} your attention`
  if (issues.value.length) return `${issues.value.length} ${issues.value.length === 1 ? 'thing' : 'things'} to keep an eye on`
  return 'Everything is running normally'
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
      <UDashboardNavbar title="Overview">
        <template #leading><UDashboardSidebarCollapse /></template>
      </UDashboardNavbar>
    </template>

    <template #body>
      <div class="mx-auto w-full max-w-6xl space-y-8 py-2">
        <SetupChecklist />
        <section>
          <div class="flex items-center gap-2.5">
            <StatusDot :status="tone" :live="true" />
            <h1 class="text-2xl font-semibold tracking-tight text-balance">{{ headline }}</h1>
          </div>
          <p class="mt-1 text-muted">
            <span class="num">{{ online }}</span> of {{ nodes.length }} machines online ·
            <span class="num">{{ runningTotal }}</span> containers running
            <template v-if="tone === 'error' && warnings"> · <span class="num">{{ warnings }}</span> {{ warnings === 1 ? 'warning' : 'warnings' }}</template>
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
                <span class="min-w-0 flex-1 truncate text-sm">
                  {{ i.title }}
                  <span class="text-muted"> on {{ i.nodeName }}</span>
                </span>
                <span class="flex shrink-0 items-center gap-1 text-xs text-muted transition-colors group-hover:text-default">
                  {{ i.action }}
                  <UIcon name="i-lucide-arrow-right" class="size-3.5 transition-transform group-hover:translate-x-0.5" />
                </span>
              </NuxtLink>
            </li>
          </ul>
        </section>

        <section>
          <div class="mb-3 flex items-center justify-between">
            <h2 class="text-sm font-medium text-muted">Machines</h2>
            <UButton to="/settings" icon="i-lucide-plus" label="Add machine" color="neutral" variant="ghost" size="sm" />
          </div>
          <div class="grid gap-4 md:grid-cols-2 xl:grid-cols-3">
            <MachineCard v-for="s in list" :key="s.node.id" :state="s" :issue-count="issueCount(s.node.id)" />
            <NuxtLink
              v-if="nodes.length < 3"
              to="/settings"
              class="flex min-h-40 flex-col items-center justify-center gap-2 rounded-xl border border-dashed border-default p-5 text-center text-sm text-muted transition hover:border-accented hover:text-default"
            >
              <UIcon name="i-lucide-plus" class="size-5" />
              <span class="font-medium">Add your Raspberry Pi or NAS</span>
              <span class="max-w-60 text-xs text-dimmed">Install Nexus there, then connect it with its address and token.</span>
            </NuxtLink>
          </div>
        </section>
      </div>
    </template>
  </UDashboardPanel>
</template>
