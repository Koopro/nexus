<script setup lang="ts">
const route = useRoute()
const node = computed(() => String(route.params.node))
const { info } = useNodeInfo(node)
const url = computed(() => nodeWsUrl(node.value, 'shell'))
</script>

<template>
  <UDashboardPanel :id="`terminal-${node}`" :ui="{ body: 'p-0 sm:p-0' }">
    <template #header>
      <NodeShell :node="node" />
    </template>
    <template #body>
      <div v-if="info && !info.features.host_shell" class="mx-auto max-w-lg p-6 py-16 text-center">
        <UIcon name="i-lucide-lock" class="size-6 text-dimmed" />
        <h2 class="mt-3 font-semibold">The terminal is turned off on this machine</h2>
        <p class="mt-1 text-sm text-muted">
          It would give full shell access as the user Nexus runs as. To turn it on, set
          <code class="rounded bg-elevated px-1 font-mono text-xs">host_shell = true</code> under
          <code class="rounded bg-elevated px-1 font-mono text-xs">[features]</code> in
          <code class="rounded bg-elevated px-1 font-mono text-xs">/etc/nexus/nexus.toml</code> and restart Nexus.
        </p>
      </div>
      <div v-else-if="info" class="h-full p-4">
        <XTerm :url="url" />
      </div>
    </template>
  </UDashboardPanel>
</template>
