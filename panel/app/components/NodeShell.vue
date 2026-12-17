<script setup lang="ts">
/** Header for every page of one machine: name, live status and the Dashboard / Containers / Terminal tabs. */
const props = defineProps<{ node: string; title?: string }>()
const { t } = useI18n()
const { nodes } = useNodes()
const { list, issues } = useFleet()
const entry = computed(() => nodes.value.find((n) => n.id === props.node))
const state = computed(() => list.value.find((s) => s.node.id === props.node))
const status = computed(() => {
  const s = state.value
  if (!s || s.loading) return 'loading' as const
  if (s.error) return 'error' as const
  return issues.value.some((i) => i.node === props.node) ? ('warning' as const) : ('ok' as const)
})
const running = computed(() => state.value?.containers?.filter((c) => c.state === 'running').length)

const tabs = computed(() => [
  { label: t('node.tabs.dashboard'), icon: 'i-lucide-gauge', to: `/nodes/${props.node}`, exact: true },
  { label: t('node.tabs.containers'), icon: 'i-lucide-container', to: `/nodes/${props.node}/containers`, badge: running.value != null ? String(running.value) : undefined },
  { label: t('node.tabs.terminal'), icon: 'i-lucide-square-terminal', to: `/nodes/${props.node}/terminal` },
])
</script>

<template>
  <UDashboardNavbar :ui="{ title: 'gap-2.5' }">
    <template #leading><UDashboardSidebarCollapse /></template>
    <template #title>
      <StatusDot :status="status" :live="true" />
      <span class="truncate">{{ title ?? entry?.name ?? node }}</span>
      <span v-if="state?.system && !title" class="hidden truncate text-sm font-normal text-muted sm:inline">
        {{ state.system.os }} · {{ state.system.arch }}
      </span>
    </template>
    <template #right><slot name="right" /></template>
  </UDashboardNavbar>
  <UDashboardToolbar class="py-0">
    <UNavigationMenu :items="tabs" highlight class="-mx-1 flex-1" :ui="{ link: 'py-3' }" />
    <slot name="toolbar" />
  </UDashboardToolbar>
</template>
