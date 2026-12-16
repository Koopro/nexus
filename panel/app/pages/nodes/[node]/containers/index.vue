<script setup lang="ts">
import type { Container } from '~/composables/types'

const route = useRoute()
const node = computed(() => String(route.params.node))
const { nodes } = useNodes()
const entry = computed(() => nodes.value.find((n) => n.id === node.value))
const toast = useToast()

const list = usePolling(() => api<Container[]>(nodePath(node.value, 'containers')), 5000)
const q = ref('')
const showStopped = ref(true)
const busy = ref<Record<string, string>>({})

const filtered = computed(() => {
  const term = q.value.toLowerCase()
  return (list.data.value ?? []).filter(
    (c) =>
      (showStopped.value || c.state === 'running') &&
      (!term || c.name.toLowerCase().includes(term) || c.image.toLowerCase().includes(term) || c.compose_project?.toLowerCase().includes(term)),
  )
})
const runningCount = computed(() => list.data.value?.filter((c) => c.state === 'running').length ?? 0)

async function act(c: Container, action: string) {
  busy.value = { ...busy.value, [c.id]: action }
  try {
    await api(nodePath(node.value, `containers/${c.id}/${action}`), { method: 'POST' })
    toast.add({ title: `${c.name}: ${action} done`, color: 'success', icon: 'i-lucide-circle-check' })
    await list.refresh()
  } catch (e) {
    toast.add({ title: `${c.name}: ${action} failed`, description: apiError(e), color: 'error' })
  } finally {
    const { [c.id]: _, ...rest } = busy.value
    busy.value = rest
  }
}
</script>

<template>
  <UDashboardPanel :id="`containers-${node}`">
    <template #header>
      <UDashboardNavbar :title="`Containers · ${entry?.name ?? node}`">
        <template #leading><UDashboardSidebarCollapse /></template>
      </UDashboardNavbar>
      <UDashboardToolbar>
        <UInput v-model="q" icon="i-lucide-search" placeholder="Filter by name, image or stack" class="w-full max-w-xs" />
        <USwitch v-model="showStopped" label="Show stopped" />
        <span class="ml-auto text-sm text-muted">{{ runningCount }} of {{ list.data.value?.length ?? 0 }} running</span>
      </UDashboardToolbar>
    </template>

    <template #body>
      <UAlert v-if="list.error.value" color="error" variant="subtle" icon="i-lucide-circle-alert" :title="list.error.value" />
      <USkeleton v-else-if="list.loading.value" class="h-48 w-full" />
      <div v-else class="overflow-x-auto rounded-lg border border-default">
        <table class="w-full text-sm">
          <thead class="bg-elevated/50 text-left text-muted">
            <tr>
              <th class="px-3 py-2 font-medium">Name</th>
              <th class="px-3 py-2 font-medium">State</th>
              <th class="hidden px-3 py-2 font-medium md:table-cell">Image</th>
              <th class="hidden px-3 py-2 font-medium lg:table-cell">Ports</th>
              <th class="px-3 py-2 text-right font-medium">Actions</th>
            </tr>
          </thead>
          <tbody>
            <tr v-for="c in filtered" :key="c.id" class="border-t border-default hover:bg-elevated/30">
              <td class="px-3 py-2">
                <NuxtLink :to="`/nodes/${node}/containers/${c.id}`" class="font-medium hover:text-primary">{{ c.name }}</NuxtLink>
                <p v-if="c.compose_project" class="text-xs text-muted">{{ c.compose_project }} / {{ c.compose_service }}</p>
              </td>
              <td class="px-3 py-2">
                <UBadge :color="stateColor(c.state)" variant="subtle" :label="c.state" />
                <p class="mt-0.5 text-xs text-muted">{{ c.status }}</p>
              </td>
              <td class="hidden max-w-64 truncate px-3 py-2 font-mono text-xs md:table-cell">{{ c.image }}</td>
              <td class="hidden px-3 py-2 font-mono text-xs lg:table-cell">{{ c.ports.join(', ') || '–' }}</td>
              <td class="px-3 py-2">
                <div class="flex justify-end gap-1">
                  <UTooltip v-if="c.state !== 'running'" text="Start">
                    <UButton size="xs" color="neutral" variant="ghost" icon="i-lucide-play" :loading="busy[c.id] === 'start'" @click="act(c, 'start')" />
                  </UTooltip>
                  <template v-else>
                    <UTooltip text="Restart">
                      <UButton size="xs" color="neutral" variant="ghost" icon="i-lucide-rotate-cw" :loading="busy[c.id] === 'restart'" @click="act(c, 'restart')" />
                    </UTooltip>
                    <UTooltip text="Stop">
                      <UButton size="xs" color="neutral" variant="ghost" icon="i-lucide-square" :loading="busy[c.id] === 'stop'" @click="act(c, 'stop')" />
                    </UTooltip>
                    <UTooltip text="Console">
                      <UButton size="xs" color="neutral" variant="ghost" icon="i-lucide-square-terminal" :to="`/nodes/${node}/containers/${c.id}?tab=console`" />
                    </UTooltip>
                  </template>
                  <UTooltip text="Logs">
                    <UButton size="xs" color="neutral" variant="ghost" icon="i-lucide-scroll-text" :to="`/nodes/${node}/containers/${c.id}?tab=logs`" />
                  </UTooltip>
                </div>
              </td>
            </tr>
            <tr v-if="!filtered.length">
              <td colspan="5" class="px-3 py-8 text-center text-muted">No containers match.</td>
            </tr>
          </tbody>
        </table>
      </div>
    </template>
  </UDashboardPanel>
</template>
