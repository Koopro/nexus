<script setup lang="ts">
import type { Container, NodeEntry, Snapshot } from '~/composables/types'

const props = defineProps<{ node: NodeEntry }>()
const sys = usePolling(() => api<Snapshot>(nodePath(props.node.id, 'system')), 5000)
const containers = usePolling(() => api<Container[]>(nodePath(props.node.id, 'containers')), 15000)

const running = computed(() => containers.data.value?.filter((c) => c.state === 'running').length ?? 0)
const mainDisk = computed(() => {
  const d = sys.data.value?.disks ?? []
  return d.find((x) => x.mount === '/') ?? d[0]
})
const online = computed(() => !!sys.data.value && !sys.error.value)
</script>

<template>
  <UCard class="transition hover:ring-(--ui-primary)/40" :ui="{ body: 'space-y-4' }">
    <template #header>
      <NuxtLink :to="`/nodes/${node.id}`" class="flex items-center gap-3">
        <UIcon :name="node.local ? 'i-lucide-server' : 'i-lucide-cpu'" class="size-5 text-muted" />
        <div class="min-w-0 flex-1">
          <p class="truncate font-semibold">{{ node.name }}</p>
          <p class="truncate text-xs text-muted">
            {{ sys.data.value?.os || (node.local ? 'This machine' : node.url) }}
          </p>
        </div>
        <UBadge
          :color="sys.loading.value ? 'neutral' : online ? 'success' : 'error'"
          variant="subtle"
          :label="sys.loading.value ? 'Checking' : online ? 'Online' : 'Offline'"
          :icon="online ? 'i-lucide-circle-check' : sys.loading.value ? 'i-lucide-loader' : 'i-lucide-circle-x'"
        />
      </NuxtLink>
    </template>

    <template v-if="sys.data.value">
      <UsageBar label="CPU" :value="sys.data.value.cpu.usage" :detail="`${sys.data.value.cpu.cores} cores`" />
      <UsageBar
        label="Memory"
        :value="percentOf(sys.data.value.memory.used, sys.data.value.memory.total)"
        :detail="`${formatBytes(sys.data.value.memory.used)} / ${formatBytes(sys.data.value.memory.total)}`"
      />
      <UsageBar
        v-if="mainDisk"
        :label="`Disk ${mainDisk.mount}`"
        :value="percentOf(mainDisk.total - mainDisk.available, mainDisk.total)"
        :detail="`${formatBytes(mainDisk.available)} free`"
      />
      <div class="flex justify-between text-xs text-muted">
        <span>Up {{ formatUptime(sys.data.value.uptime_secs) }}</span>
        <span v-if="containers.data.value">{{ running }}/{{ containers.data.value.length }} containers running</span>
      </div>
    </template>
    <p v-else-if="sys.error.value" class="text-sm text-error">{{ sys.error.value }}</p>
    <USkeleton v-else class="h-24 w-full" />
  </UCard>
</template>
