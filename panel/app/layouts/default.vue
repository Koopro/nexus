<script setup lang="ts">
import type { NavigationMenuItem, CommandPaletteGroup, CommandPaletteItem } from '@nuxt/ui'

const { nodes, refresh } = useNodes()
const { list, issues } = useFleet()
useFleetPoller()
const { down: monitorsDown, refresh: refreshMonitors } = useMonitors()
usePolling(refreshMonitors, 30000)
const { active: alertsActive, refresh: refreshAlerts } = useAlerts()
usePolling(refreshAlerts, 30000)
const { failing: backupsFailing, refresh: refreshBackups } = useBackups()
usePolling(refreshBackups, 60000)
const toast = useToast()
const { load: loadDashboard } = useDashboard()
const { t } = useI18n()
const { me, can } = useMe()
// Admins see when a new Nexus is out. The hub looks for releases itself; this only reads its answer.
const { state: nexusUpdate, refresh: refreshNexusUpdate } = useNexusUpdate()
usePolling(() => (can('admin') ? refreshNexusUpdate() : Promise.resolve(null)), 15 * 60 * 1000)
watch(() => can('admin'), (admin) => admin && refreshNexusUpdate().catch(() => {}))

onMounted(async () => {
  // Also brings the shared look (accent color, corners) in line with the hub.
  loadDashboard().catch(() => {})
  try {
    await refresh()
  } catch (e) {
    toast.add({ title: t('nav.loadMachinesFailed'), description: apiError(e), color: 'error' })
  }
})

function nodeStatus(id: string) {
  const s = list.value.find((x) => x.node.id === id)
  if (!s || s.loading) return 'loading' as const
  if (s.error) return 'error' as const
  return issues.value.some((i) => i.node === id) ? ('warning' as const) : ('ok' as const)
}

const top = computed<NavigationMenuItem[]>(() => [
  { label: t('nav.dashboard'), icon: 'i-lucide-layout-dashboard', to: '/dashboard' },
  {
    label: t('nav.overview'),
    icon: 'i-lucide-layout-grid',
    to: '/',
    exact: true,
    badge: issues.value.length ? { label: String(issues.value.length), color: issues.value.some((i) => i.level === 'error') ? 'error' : 'warning', variant: 'subtle' } : undefined,
  },
  {
    label: t('uptime.title'),
    icon: 'i-lucide-activity',
    to: '/monitors',
    badge: monitorsDown.value ? { label: String(monitorsDown.value), color: 'error', variant: 'subtle' } : undefined,
  },
  {
    label: t('alerts.title'),
    icon: 'i-lucide-bell-ring',
    to: '/alerts',
    badge: alertsActive.value ? { label: String(alertsActive.value), color: 'error', variant: 'subtle' } : undefined,
  },
  {
    label: t('backups.title'),
    icon: 'i-lucide-archive',
    to: '/backups',
    badge: backupsFailing.value ? { label: String(backupsFailing.value), color: 'error', variant: 'subtle' } : undefined,
  },
  { label: t('nav.network'), icon: 'i-lucide-network', to: '/network' },
  { label: t('wake.nav'), icon: 'i-lucide-sunrise', to: '/wake' },
  { label: t('homeassistant.nav'), icon: 'i-lucide-house', to: '/homeassistant' },
])
const machines = computed<NavigationMenuItem[]>(() =>
  nodes.value.map((n) => ({ label: n.name, to: `/nodes/${n.id}`, slot: 'machine' as const, value: n.id })),
)
const bottom = computed<NavigationMenuItem[]>(() => [
  ...(can('admin')
    ? [
        { label: t('nav.setupGuide'), icon: 'i-lucide-list-checks', to: '/setup' },
        { label: t('nav.manageMachines'), icon: 'i-lucide-settings-2', to: '/settings' },
        {
          label: t('selfupdate.nav'),
          icon: 'i-lucide-circle-arrow-up',
          to: '/update',
          badge: nexusUpdate.value?.available ? { label: t('selfupdate.new'), color: 'primary' as const, variant: 'subtle' as const } : undefined,
        },
        { label: t('users.title'), icon: 'i-lucide-users', to: '/users' },
        { label: t('audit.title'), icon: 'i-lucide-scroll-text', to: '/audit' },
      ]
    : []),
  { label: t('nav.personalize'), icon: 'i-lucide-palette', to: '/appearance' },
  { label: me.value?.username ?? t('account.title'), icon: 'i-lucide-circle-user', to: '/account' },
])

const searchGroups = computed<CommandPaletteGroup<CommandPaletteItem>[]>(() => [
  {
    id: 'machines',
    label: t('nav.machines'),
    items: nodes.value.flatMap((n) => [
      { label: n.name, suffix: t('node.tabs.dashboard'), icon: 'i-lucide-gauge', to: `/nodes/${n.id}` },
      { label: n.name, suffix: t('node.tabs.containers'), icon: 'i-lucide-container', to: `/nodes/${n.id}/containers` },
      ...(can('admin') ? [{ label: n.name, suffix: t('node.tabs.terminal'), icon: 'i-lucide-square-terminal', to: `/nodes/${n.id}/terminal` }] : []),
    ]),
  },
  {
    id: 'containers',
    label: t('nav.containers'),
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
    label: t('nav.actions'),
    items: [
      { label: t('nav.addMachine'), icon: 'i-lucide-plus', to: '/settings' },
      { label: t('nav.dashboard'), icon: 'i-lucide-layout-dashboard', to: '/dashboard' },
      { label: t('nav.personalize'), icon: 'i-lucide-palette', to: '/appearance' },
      { label: t('nav.networkMap'), icon: 'i-lucide-network', to: '/network' },
      { label: t('wake.nav'), icon: 'i-lucide-sunrise', to: '/wake' },
      { label: t('uptime.add'), icon: 'i-lucide-activity', to: '/monitors' },
      { label: t('alerts.title'), icon: 'i-lucide-bell-ring', to: '/alerts' },
      { label: t('backups.title'), icon: 'i-lucide-archive', to: '/backups' },
      { label: t('account.title'), icon: 'i-lucide-circle-user', to: '/account' },
      ...(can('admin')
        ? [
            { label: t('nav.setupGuide'), icon: 'i-lucide-list-checks', to: '/setup' },
            { label: t('selfupdate.nav'), icon: 'i-lucide-circle-arrow-up', to: '/update' },
            { label: t('users.title'), icon: 'i-lucide-users', to: '/users' },
            { label: t('audit.title'), icon: 'i-lucide-scroll-text', to: '/audit' },
          ]
        : []),
    ],
  },
])

async function logout() {
  await api('/api/auth/logout', { method: 'POST' }).catch(() => {})
  useState('authed').value = false
  me.value = null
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

        <p v-if="!collapsed" class="mt-3 px-2.5 text-xs font-medium text-dimmed">{{ t('nav.machines') }}</p>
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
          <LanguageSwitch />
          <UTooltip :text="t('nav.signOut')">
            <UButton icon="i-lucide-log-out" color="neutral" variant="ghost" :aria-label="t('nav.signOut')" @click="logout" />
          </UTooltip>
        </div>
      </template>
    </UDashboardSidebar>

    <UDashboardSearch :groups="searchGroups" :placeholder="t('nav.searchPlaceholder')" />

    <slot />
  </UDashboardGroup>
</template>
