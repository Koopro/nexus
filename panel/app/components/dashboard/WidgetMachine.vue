<script setup lang="ts">
import type { MachineWidget } from '~/composables/useDashboard'

const props = defineProps<{ widget: MachineWidget; editing?: boolean }>()
const { t } = useI18n()
const { list, issues } = useFleet()
const state = computed(() => list.value.find((s) => s.node.id === props.widget.node))
const s = computed(() => state.value?.system)
const disk = computed(() => {
  const d = s.value?.disks ?? []
  return d.find((x) => x.mount === '/' || x.mount === '/host') ?? d[0]
})
const status = computed(() => {
  const st = state.value
  if (!st || st.loading) return 'loading' as const
  if (st.error) return 'error' as const
  return issues.value.some((i) => i.node === props.widget.node) ? ('warning' as const) : ('ok' as const)
})
</script>

<template>
  <component :is="editing ? 'div' : resolveComponent('NuxtLink')" :to="editing ? undefined : `/nodes/${widget.node}`" class="flex h-full flex-col p-4">
    <div class="flex items-center gap-2">
      <StatusDot :status="status" :live="true" />
      <p class="truncate font-semibold tracking-tight">{{ state?.node.name ?? widget.node }}</p>
    </div>
    <p class="mt-0.5 truncate text-sm text-muted">
      <template v-if="!state">{{ t('dashboard.machine.gone') }}</template>
      <template v-else-if="state.error">{{ t('common.unreachable') }}</template>
      <template v-else-if="s">{{ t('machine.osUp', { os: s.os, up: formatUptime(s.uptime_secs) }) }}</template>
      <template v-else>{{ t('machine.connecting') }}</template>
    </p>
    <div v-if="s" class="mt-auto grid gap-3 pt-3" :class="widget.w > 2 ? 'grid-cols-3' : 'grid-cols-1'">
      <Meter label="CPU" :value="s.cpu.usage" />
      <Meter :label="t('node.memory')" :value="percentOf(s.memory.used, s.memory.total)" />
      <Meter v-if="disk && (widget.w > 2 || widget.h > 2)" :label="t('machine.disk')" :value="percentOf(disk.total - disk.available, disk.total)" />
    </div>
  </component>
</template>
