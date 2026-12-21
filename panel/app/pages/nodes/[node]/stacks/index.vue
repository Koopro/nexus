<script setup lang="ts">
import type { StackRow } from '~/composables/docker'

const route = useRoute()
const node = computed(() => String(route.params.node))
const { t } = useI18n()
const canManage = useCanManage(node)

const list = usePolling(() => api<{ stacks: StackRow[]; compose: { version: string } | null }>(nodePath(node.value, 'stacks')), 5000)
const q = ref('')
const stacks = computed(() => {
  const term = q.value.trim().toLowerCase()
  return (list.data.value?.stacks ?? []).filter((s) => !term || s.name.includes(term) || s.services.some((x) => x.toLowerCase().includes(term)))
})

function dot(s: StackRow) {
  if (!s.total) return 'idle' as const
  if (s.running === s.total) return 'ok' as const
  return s.running ? ('warning' as const) : ('idle' as const)
}
function originLabel(s: StackRow) {
  return t(`docker.stacks.origin.${s.origin ?? 'external'}`)
}
</script>

<template>
  <UDashboardPanel :id="`stacks-${node}`">
    <template #header>
      <NodeShell :node="node">
        <template #right>
          <UButton v-if="canManage" icon="i-lucide-plus" :label="t('docker.stacks.new')" :to="`/nodes/${node}/stacks/new`" :disabled="list.data.value?.compose === null" />
        </template>
      </NodeShell>
    </template>

    <template #body>
      <div class="mx-auto w-full max-w-7xl space-y-5">
        <UAlert
          v-if="list.data.value && list.data.value.compose === null"
          color="warning"
          variant="subtle"
          icon="i-lucide-package-x"
          :title="t('docker.stacks.composeMissing')"
          :description="t('docker.stacks.composeMissingHint')"
        />
        <UInput v-model="q" icon="i-lucide-search" :placeholder="t('docker.filter')" :aria-label="t('docker.filter')" class="w-full sm:w-72" />

        <UAlert v-if="list.error.value" color="error" variant="subtle" icon="i-lucide-circle-alert" :title="list.error.value" />
        <div v-else-if="list.loading.value" class="space-y-2">
          <USkeleton v-for="i in 4" :key="i" class="h-16 rounded-lg" />
        </div>
        <div v-else-if="!stacks.length" class="rounded-xl border border-dashed border-default py-16 text-center">
          <UIcon name="i-lucide-layers" class="size-6 text-dimmed" />
          <p class="mt-2 font-medium">{{ q ? t('docker.noMatch') : t('docker.stacks.empty') }}</p>
          <p v-if="!q" class="mx-auto max-w-md text-sm text-muted">{{ t('docker.stacks.emptyHint') }}</p>
          <UButton v-if="!q && canManage && list.data.value?.compose" class="mt-4" icon="i-lucide-plus" :label="t('docker.stacks.new')" :to="`/nodes/${node}/stacks/new`" />
        </div>

        <ul v-else class="divide-y divide-default overflow-hidden rounded-xl border border-default">
          <li v-for="s in stacks" :key="s.name">
            <NuxtLink :to="`/nodes/${node}/stacks/${s.name}`" class="group flex items-center gap-4 px-4 py-3 transition hover:bg-elevated/30">
              <StatusDot :status="dot(s)" />
              <div class="min-w-0 flex-1">
                <p class="truncate font-medium group-hover:text-primary">{{ s.name }}</p>
                <p class="truncate text-sm text-muted">
                  {{ s.total ? t('docker.stacks.running', { running: s.running, total: s.total }) : t('docker.stacks.notDeployed') }}
                  <span v-if="s.services.length" class="text-dimmed"> · {{ s.services.join(', ') }}</span>
                </p>
              </div>
              <UBadge :color="s.origin === 'portainer' ? 'warning' : 'neutral'" variant="subtle" size="sm" :label="originLabel(s)" />
              <UIcon name="i-lucide-chevron-right" class="size-4 text-dimmed" />
            </NuxtLink>
          </li>
        </ul>
      </div>
    </template>
  </UDashboardPanel>
</template>
