<script setup lang="ts">
const { nodes } = useNodes()
</script>

<template>
  <UDashboardPanel id="overview">
    <template #header>
      <UDashboardNavbar title="Overview">
        <template #leading><UDashboardSidebarCollapse /></template>
        <template #right>
          <UButton to="/settings" icon="i-lucide-plus" label="Add node" color="neutral" variant="outline" />
        </template>
      </UDashboardNavbar>
    </template>
    <template #body>
      <div class="grid gap-4 sm:grid-cols-2 xl:grid-cols-3">
        <NodeCard v-for="n in nodes" :key="n.id" :node="n" />
      </div>
      <UAlert
        v-if="nodes.length === 1"
        class="mt-6"
        icon="i-lucide-info"
        color="neutral"
        variant="subtle"
        title="Only this machine is connected"
        description="Install Nexus on your Raspberry Pi or NAS, then add it under Nodes to control it from here."
      />
    </template>
  </UDashboardPanel>
</template>
