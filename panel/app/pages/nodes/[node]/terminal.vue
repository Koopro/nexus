<script setup lang="ts">
const route = useRoute()
const node = computed(() => String(route.params.node))
const { nodes } = useNodes()
const entry = computed(() => nodes.value.find((n) => n.id === node.value))
const { info } = useNodeInfo(node)
const url = computed(() => nodeWsUrl(node.value, 'shell'))
</script>

<template>
  <UDashboardPanel :id="`terminal-${node}`">
    <template #header>
      <UDashboardNavbar :title="`Terminal · ${entry?.name ?? node}`">
        <template #leading><UDashboardSidebarCollapse /></template>
      </UDashboardNavbar>
    </template>
    <template #body>
      <UAlert
        v-if="info && !info.features.host_shell"
        icon="i-lucide-lock"
        color="neutral"
        variant="subtle"
        title="The host shell is turned off on this node"
        description="Set host_shell = true under [features] in /etc/nexus/nexus.toml on that machine and restart Nexus. The shell runs as the user Nexus runs as."
      />
      <div v-else-if="info" class="h-[calc(100dvh-8rem)]">
        <XTerm :url="url" />
      </div>
    </template>
  </UDashboardPanel>
</template>
