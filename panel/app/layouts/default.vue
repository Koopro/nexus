<script setup lang="ts">
import type { NavigationMenuItem, CommandPaletteGroup, CommandPaletteItem } from '@nuxt/ui'

const { nodes, refresh } = useNodes()
const { list, issues } = useFleet()
useFleetPoller()
const toast = useToast()

onMounted(async () => {
  try {
    await refresh()
  } catch (e) {
    toast.add({ title: 'Could not load your machines', description: apiError(e), color: 'error' })
  }
})

function nodeStatus(id: string) {
  const s = list.value.find((x) => x.node.id === id)
  if (!s || s.loading) return 'loading' as const
  if (s.error) return 'error' as const
  return issues.value.some((i) => i.node === id) ? ('warning' as const) : ('ok' as const)
}

const top = computed<NavigationMenuItem[]>(() => [
  {
    label: 'Overview',
    icon: 'i-lucide-layout-grid',
    to: '/',
    exact: true,
    badge: issues.value.length ? { label: String(issues.value.length), color: issues.value.some((i) => i.level === 'error') ? 'error' : 'warning', variant: 'subtle' } : undefined,
  },
  { label: 'Network', icon: 'i-lucide-network', to: '/network' },
])
const machines = computed<NavigationMenuItem[]>(() =>
  nodes.value.map((n) => ({ label: n.name, to: `/nodes/${n.id}`, slot: 'machine' as const, value: n.id })),
)
const bottom: NavigationMenuItem[] = [
  { label: 'Setup guide', icon: 'i-lucide-list-checks', to: '/setup' },
  { label: 'Manage machines', icon: 'i-lucide-settings-2', to: '/settings' },
]

const searchGroups = computed<CommandPaletteGroup<CommandPaletteItem>[]>(() => [
  {
    id: 'machines',
    label: 'Machines',
    items: nodes.value.flatMap((n) => [
      { label: n.name, suffix: 'Dashboard', icon: 'i-lucide-gauge', to: `/nodes/${n.id}` },
      { label: n.name, suffix: 'Containers', icon: 'i-lucide-container', to: `/nodes/${n.id}/containers` },
      { label: n.name, suffix: 'Terminal', icon: 'i-lucide-square-terminal', to: `/nodes/${n.id}/terminal` },
    ]),
  },
  {
    id: 'containers',
    label: 'Containers',
    items: list.value.flatMap((s) =>
      (s.containers ?? []).map((c) => ({
        label: c.name,
        suffix: `${s.node.name} · ${c.state}`,
        icon: 'i-lucide-box',
        to: `/nodes/${s.node.id}/containers/${c.id}`,
      })),
    ),
  },
  {
    id: 'actions',
    label: 'Actions',
    items: [
      { label: 'Add a machine', icon: 'i-lucide-plus', to: '/settings' },
      { label: 'Network map', icon: 'i-lucide-network', to: '/network' },
      { label: 'Setup guide', icon: 'i-lucide-list-checks', to: '/setup' },
    ],
  },
])

async function logout() {
  await api('/api/auth/logout', { method: 'POST' }).catch(() => {})
  useState('authed').value = false
  await navigateTo('/login')
}
</script>

<template>
  <UDashboardGroup unit="rem">
    <UDashboardSidebar collapsible resizable :default-size="15" :min-size="12" :max-size="22" class="bg-elevated/40">
      <template #header="{ collapsed }">
        <NuxtLink to="/" class="flex items-center gap-2.5 px-1">
          <img src="/favicon.svg" alt="" class="size-6" />
          <span v-if="!collapsed" class="text-[15px] font-semibold tracking-tight">Nexus</span>
        </NuxtLink>
      </template>

      <template #default="{ collapsed }">
        <UDashboardSearchButton :collapsed="collapsed" class="bg-transparent ring-default" />
        <UNavigationMenu :collapsed="collapsed" :items="top" orientation="vertical" tooltip />

        <p v-if="!collapsed" class="mt-3 px-2.5 text-xs font-medium text-dimmed">Machines</p>
        <UNavigationMenu :collapsed="collapsed" :items="machines" orientation="vertical" tooltip>
          <template #machine-leading="{ item }">
            <span class="flex size-5 items-center justify-center">
              <StatusDot :status="nodeStatus(String((item as { value?: string }).value))" />
            </span>
          </template>
        </UNavigationMenu>

        <UNavigationMenu :collapsed="collapsed" :items="bottom" orientation="vertical" tooltip class="mt-auto" />
      </template>

      <template #footer="{ collapsed }">
        <div class="flex w-full items-center gap-1" :class="collapsed ? 'flex-col' : ''">
          <UColorModeButton />
          <UTooltip text="Sign out">
            <UButton icon="i-lucide-log-out" color="neutral" variant="ghost" aria-label="Sign out" @click="logout" />
          </UTooltip>
        </div>
      </template>
    </UDashboardSidebar>

    <UDashboardSearch :groups="searchGroups" placeholder="Jump to a machine, container or action…" />

    <slot />
  </UDashboardGroup>
</template>
