<script setup lang="ts">
import type { NavigationMenuItem } from '@nuxt/ui'

const { nodes, refresh } = useNodes()
const route = useRoute()
const toast = useToast()

onMounted(async () => {
  try {
    await refresh()
  } catch (e) {
    toast.add({ title: 'Could not load nodes', description: apiError(e), color: 'error' })
  }
})

const items = computed<NavigationMenuItem[][]>(() => [
  [
    { label: 'Overview', icon: 'i-lucide-layout-grid', to: '/', exact: true },
    ...nodes.value.map((n) => ({
      label: n.name,
      icon: n.local ? 'i-lucide-server' : 'i-lucide-cpu',
      defaultOpen: route.path.startsWith(`/nodes/${n.id}`),
      children: [
        { label: 'Dashboard', icon: 'i-lucide-gauge', to: `/nodes/${n.id}`, exact: true },
        { label: 'Containers', icon: 'i-lucide-container', to: `/nodes/${n.id}/containers` },
        { label: 'Terminal', icon: 'i-lucide-square-terminal', to: `/nodes/${n.id}/terminal` },
      ],
    })),
  ],
  [{ label: 'Nodes', icon: 'i-lucide-settings', to: '/settings' }],
])

async function logout() {
  await api('/api/auth/logout', { method: 'POST' }).catch(() => {})
  useState('authed').value = false
  await navigateTo('/login')
}
</script>

<template>
  <UDashboardGroup unit="rem">
    <UDashboardSidebar collapsible resizable :default-size="16" class="bg-elevated/25">
      <template #header="{ collapsed }">
        <NuxtLink to="/" class="flex items-center gap-2 font-semibold">
          <img src="/favicon.svg" alt="" class="size-6" />
          <span v-if="!collapsed">Nexus</span>
        </NuxtLink>
      </template>

      <template #default="{ collapsed }">
        <UNavigationMenu :collapsed="collapsed" :items="items[0]" orientation="vertical" tooltip popover />
        <UNavigationMenu :collapsed="collapsed" :items="items[1]" orientation="vertical" tooltip class="mt-auto" />
      </template>

      <template #footer="{ collapsed }">
        <div class="flex w-full items-center gap-1">
          <UColorModeButton />
          <UButton
            :label="collapsed ? undefined : 'Sign out'"
            icon="i-lucide-log-out"
            color="neutral"
            variant="ghost"
            class="flex-1"
            @click="logout"
          />
        </div>
      </template>
    </UDashboardSidebar>

    <slot />
  </UDashboardGroup>
</template>
