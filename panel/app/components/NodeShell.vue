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

const { can } = useMe()
const { info } = useNodeInfo(() => props.node)
const toolbar = useTemplateRef<HTMLElement>('toolbar')
useActiveTabInView(toolbar)
const tabs = computed(() => [
  { label: t('node.tabs.dashboard'), icon: 'i-lucide-gauge', to: `/nodes/${props.node}`, exact: true },
  { label: t('machineTimeline.tab'), icon: 'i-lucide-history', to: `/nodes/${props.node}/timeline` },
  { label: t('node.tabs.containers'), icon: 'i-lucide-container', to: `/nodes/${props.node}/containers`, badge: running.value != null ? String(running.value) : undefined },
  { label: t('docker.tabs.stacks'), icon: 'i-lucide-layers', to: `/nodes/${props.node}/stacks` },
  { label: t('docker.tabs.images'), icon: 'i-lucide-disc-3', to: `/nodes/${props.node}/images` },
  { label: t('updates.tab'), icon: 'i-lucide-refresh-cw', to: `/nodes/${props.node}/updates` },
  { label: t('docker.tabs.volumes'), icon: 'i-lucide-hard-drive', to: `/nodes/${props.node}/volumes` },
  { label: t('docker.tabs.networks'), icon: 'i-lucide-waypoints', to: `/nodes/${props.node}/networks` },
  ...(info.value?.features.services ? [{ label: t('services.title'), icon: 'i-lucide-cog', to: `/nodes/${props.node}/services` }] : []),
  // The host shell is root on the machine: admins only.
  ...(can('admin') ? [{ label: t('node.tabs.terminal'), icon: 'i-lucide-square-terminal', to: `/nodes/${props.node}/terminal` }] : []),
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
    <div ref="toolbar" class="nx-scroll-x -mx-1 min-w-0 flex-1 overflow-x-auto">
      <UNavigationMenu :items="tabs" highlight class="w-max min-w-full" :ui="{ list: 'min-w-max', item: 'shrink-0', link: 'py-3 whitespace-nowrap', linkLabel: 'overflow-visible' }" />
    </div>
    <slot name="toolbar" />
  </UDashboardToolbar>
</template>
