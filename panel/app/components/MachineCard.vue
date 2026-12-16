<script setup lang="ts">
import type { NodeState } from '~/composables/useFleet'

const props = defineProps<{ state: NodeState; issueCount: number }>()
const s = computed(() => props.state.system)
const mainDisk = computed(() => {
  const d = s.value?.disks ?? []
  return d.find((x) => x.mount === '/' || x.mount === '/host') ?? d[0]
})
const containers = computed(() => props.state.containers ?? [])
const running = computed(() => containers.value.filter((c) => c.state === 'running').length)
const failed = computed(() => containers.value.filter((c) => containerHealth(c) === 'failed').length)
const status = computed(() =>
  props.state.loading ? 'loading' : props.state.error ? 'error' : props.issueCount ? 'warning' : 'ok',
)
</script>

<template>
  <NuxtLink
    :to="`/nodes/${state.node.id}`"
    class="group block rounded-xl border border-default bg-default p-5 transition hover:border-accented hover:shadow-sm focus-visible:outline-2 focus-visible:outline-primary"
  >
    <div class="flex items-start gap-3">
      <div class="min-w-0 flex-1">
        <div class="flex items-center gap-2">
          <StatusDot :status="status" :live="true" />
          <h3 class="truncate font-semibold tracking-tight">{{ state.node.name }}</h3>
          <UBadge v-if="state.node.local" label="Hub" color="neutral" variant="soft" size="sm" />
        </div>
        <p class="mt-0.5 truncate text-sm text-muted">
          <template v-if="state.error"><span class="font-mono text-xs">{{ state.node.url }}</span></template>
          <template v-else-if="s">{{ s.os }} · up {{ formatUptime(s.uptime_secs) }}</template>
          <template v-else>Connecting…</template>
        </p>
      </div>
      <UIcon name="i-lucide-chevron-right" class="mt-1 size-4 text-dimmed transition group-hover:translate-x-0.5 group-hover:text-default" />
    </div>

    <div v-if="s" class="mt-5 grid grid-cols-3 gap-4">
      <Meter label="CPU" :value="s.cpu.usage" />
      <Meter label="Memory" :value="percentOf(s.memory.used, s.memory.total)" />
      <Meter v-if="mainDisk" label="Disk" :value="percentOf(mainDisk.total - mainDisk.available, mainDisk.total)" />
    </div>
    <div v-else-if="!state.error" class="mt-5 grid grid-cols-3 gap-4">
      <USkeleton v-for="i in 3" :key="i" class="h-8" />
    </div>
    <div v-else class="mt-5 rounded-lg bg-error/5 px-3 py-2.5 text-sm">
      <p class="font-medium text-error">No answer from this machine</p>
      <p class="mt-0.5 text-muted">
        {{ state.seenAt ? `Last seen ${relativeTime(state.seenAt)}.` : 'Not reached since the panel opened.' }}
        Check that it is on and Nexus is running.
      </p>
    </div>

    <div v-if="state.containers" class="mt-4 flex items-center gap-3 border-t border-default pt-3 text-sm">
      <span class="text-muted"><span class="num font-medium text-default">{{ running }}</span> of {{ containers.length }} containers running</span>
      <span v-if="failed" class="ml-auto flex items-center gap-1 text-error">
        <UIcon name="i-lucide-circle-alert" class="size-4" />{{ failed }} crashed
      </span>
    </div>
  </NuxtLink>
</template>
