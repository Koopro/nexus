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
const { simple, setSimple } = useSimple()
const switchView = () => setSimple(!simple.value).catch((e) => toast.add({ title: t('dashboard.saveFailed'), description: apiError(e), color: 'error' }))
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

// Sidebar order follows how often a page is needed, not when it was built:
// start pages, then watching, then doing, then the (growing) machine list; admin last.
const { status: setupStatus } = useSetup()
const badge = (n: number, color: 'error' | 'warning' = 'error') =>
  n ? { label: String(n), color, variant: 'subtle' as const } : undefined

const home = computed<NavigationMenuItem[]>(() => [
  {
    label: t('nav.overview'),
    icon: 'i-lucide-layout-grid',
    to: '/',
    exact: true,
    badge: badge(issues.value.length, issues.value.some((i) => i.level === 'error') ? 'error' : 'warning'),
  },
  { label: t('apps.title'), icon: 'i-lucide-shapes', to: '/apps' },
  ...(simple.value ? [] : [{ label: t('nav.dashboard'), icon: 'i-lucide-app-window', to: '/dashboard' }]),
])
const watching = computed<NavigationMenuItem[]>(() => [
  // A monitor someone set up still shows when it is down.
  ...(simple.value && !monitorsDown.value ? [] : [{ label: t('uptime.title'), icon: 'i-lucide-activity', to: '/monitors', badge: badge(monitorsDown.value) }]),
  { label: t('alerts.title'), icon: 'i-lucide-bell-ring', to: '/alerts', badge: badge(alertsActive.value) },
])
const tools = computed<NavigationMenuItem[]>(() => [
  ...(simple.value ? [] : [{ label: t('databases.title'), icon: 'i-lucide-database', to: '/databases' }]),
  { label: t('storage.title'), icon: 'i-lucide-hard-drive', to: '/storage' },
  { label: t('backups.title'), icon: 'i-lucide-archive', to: '/backups', badge: badge(backupsFailing.value) },
  ...(can('admin') ? [{ label: t('remote.title'), icon: 'i-lucide-globe', to: '/remote' }] : []),
  ...(simple.value
    ? []
    : [
        { label: t('nav.networkMap'), icon: 'i-lucide-network', to: '/network' },
        { label: t('wake.nav'), icon: 'i-lucide-sunrise', to: '/wake' },
        ...(can('admin') ? [{ label: t('ups.title'), icon: 'i-lucide-battery-charging', to: '/ups' }] : []),
        { label: t('plugins.nav'), icon: 'i-lucide-puzzle', to: '/plugins' },
      ]),
])
const machines = computed<NavigationMenuItem[]>(() =>
  nodes.value.map((n) => ({ label: n.name, to: `/nodes/${n.id}`, slot: 'machine' as const, value: n.id })),
)
// Admin pages are rarely needed day to day, so they fold into one entry that opens on its own
// while you are on one of them (or when a Nexus update waits).
const route = useRoute()
const adminPaths = ['/setup', '/settings', '/users', '/audit', '/update']
const isAdminRoute = computed(() => adminPaths.some((p) => route.path === p || route.path.startsWith(`${p}/`)))
const adminOpen = ref<string[]>([])
watch(
  () => isAdminRoute.value || !!nexusUpdate.value?.available,
  (open) => {
    if (open && !adminOpen.value.includes('admin')) adminOpen.value = [...adminOpen.value, 'admin']
  },
  { immediate: true },
)
const admin = computed<NavigationMenuItem[]>(() => {
  if (!can('admin')) return []
  const children: NavigationMenuItem[] = [
    ...(setupStatus.value?.guide_done === false
      ? [{ label: t('nav.setupGuide'), icon: 'i-lucide-list-checks', to: '/setup' }]
      : []),
    { label: t('nav.manageMachines'), icon: 'i-lucide-server-cog', to: '/settings' },
    { label: t('users.title'), icon: 'i-lucide-users', to: '/users' },
    ...(simple.value ? [] : [{ label: t('audit.title'), icon: 'i-lucide-scroll-text', to: '/audit' }]),
    {
      label: t('selfupdate.nav'),
      icon: 'i-lucide-circle-arrow-up',
      to: '/update',
      badge: nexusUpdate.value?.available ? { label: t('selfupdate.new'), color: 'primary' as const, variant: 'subtle' as const } : undefined,
    },
  ]
  const here = isAdminRoute.value
  return [
    {
      label: t('nav.groups.admin'),
      icon: 'i-lucide-shield',
      value: 'admin',
      active: here,
      badge: nexusUpdate.value?.available ? { label: t('selfupdate.new'), color: 'primary' as const, variant: 'subtle' as const } : undefined,
      children,
    },
  ]
})
const sections = computed(() =>
  [
    { id: 'home', items: home.value },
    { id: 'watching', label: t('nav.groups.watching'), items: watching.value },
    { id: 'tools', label: t('nav.groups.tools'), items: tools.value },
  ].filter((s) => s.items.length),
)

// Account things live behind the user button in the footer, so the nav only holds places.
const { locale, locales, setLocale } = useI18n()
const userMenu = computed(() => [
  [{ type: 'label' as const, label: me.value?.username ?? t('account.title'), icon: 'i-lucide-circle-user' }],
  [
    { label: t('account.title'), icon: 'i-lucide-user-cog', to: '/account' },
    { label: t('nav.personalize'), icon: 'i-lucide-palette', to: '/appearance' },
    // The view is shared by everyone on this hub, so it takes the same role as other looks.
    ...(can('operator') ? [{ label: t(simple.value ? 'nav.simpleOff' : 'nav.simpleOn'), icon: simple.value ? 'i-lucide-layout-list' : 'i-lucide-sprout', onSelect: () => void switchView() }] : []),
    {
      label: t('common.language'),
      icon: 'i-lucide-languages',
      children: locales.value.map((l) => ({
        label: l.name ?? l.code,
        icon: l.code === locale.value ? 'i-lucide-check' : undefined,
        onSelect: () => setLocale(l.code),
      })),
    },
  ],
  [{ label: t('nav.signOut'), icon: 'i-lucide-log-out', onSelect: () => logout() }],
])

const { groups: quickGroups, pending: quickPending } = useQuickActions()
const searchGroups = computed<CommandPaletteGroup<CommandPaletteItem>[]>(() => [
  {
    id: 'machines',
    label: t('nav.machines'),
    items: nodes.value.flatMap((n) => [
      { label: n.name, suffix: t('node.tabs.dashboard'), icon: 'i-lucide-gauge', to: `/nodes/${n.id}` },
      { label: n.name, suffix: t('node.tabs.containers'), icon: 'i-lucide-container', to: `/nodes/${n.id}/containers` },
      { label: n.name, suffix: t('docker.tabs.stacks'), icon: 'i-lucide-layers', to: `/nodes/${n.id}/stacks` },
      ...(can('admin') ? [{ label: n.name, suffix: t('node.tabs.terminal'), icon: 'i-lucide-square-terminal', to: `/nodes/${n.id}/terminal` }] : []),
    ]),
  },
  {
    id: 'containers',
    label: t('nav.containers'),
    items: list.value.flatMap((s) =>
      (s.containers ?? []).map((c) => ({
        label: c.name,
        suffix: `${s.node.name} · ${dockerState(c.state)}`,
        icon: 'i-lucide-box',
        to: `/nodes/${s.node.id}/containers/${c.id}`,
      })),
    ),
  },
  ...quickGroups.value,
  {
    id: 'actions',
    label: t('nav.actions'),
    items: [
      { label: t('nav.overview'), icon: 'i-lucide-layout-grid', to: '/' },
      { label: t('apps.title'), icon: 'i-lucide-shapes', to: '/apps' },
      { label: t('nav.dashboard'), icon: 'i-lucide-layout-dashboard', to: '/dashboard' },
      { label: t('uptime.add'), icon: 'i-lucide-activity', to: '/monitors' },
      { label: t('alerts.title'), icon: 'i-lucide-bell-ring', to: '/alerts' },
      { label: t('databases.title'), icon: 'i-lucide-database', to: '/databases' },
      { label: t('storage.title'), icon: 'i-lucide-hard-drive', to: '/storage' },
      { label: t('backups.title'), icon: 'i-lucide-archive', to: '/backups' },
      { label: t('nav.networkMap'), icon: 'i-lucide-network', to: '/network' },
      { label: t('wake.nav'), icon: 'i-lucide-sunrise', to: '/wake' },
      { label: t('plugins.nav'), icon: 'i-lucide-puzzle', to: '/plugins' },
      ...(can('admin')
        ? [
            { label: t('nav.addMachine'), icon: 'i-lucide-plus', to: '/settings' },
            { label: t('remote.title'), icon: 'i-lucide-globe', to: '/remote' },
            { label: t('ups.title'), icon: 'i-lucide-battery-charging', to: '/ups' },
            { label: t('nav.setupGuide'), icon: 'i-lucide-list-checks', to: '/setup' },
            { label: t('users.title'), icon: 'i-lucide-users', to: '/users' },
            { label: t('audit.title'), icon: 'i-lucide-scroll-text', to: '/audit' },
            { label: t('selfupdate.nav'), icon: 'i-lucide-circle-arrow-up', to: '/update' },
          ]
        : []),
      { label: t('account.title'), icon: 'i-lucide-circle-user', to: '/account' },
      { label: t('nav.personalize'), icon: 'i-lucide-palette', to: '/appearance' },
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

        <nav class="flex flex-col gap-4" :aria-label="t('nav.main')">
          <section v-for="s in sections" :key="s.id" :aria-label="s.label">
            <h2 v-if="s.label && !collapsed" class="mb-1 px-2.5 text-xs font-medium text-dimmed">{{ s.label }}</h2>
            <UNavigationMenu :collapsed="collapsed" :items="s.items" orientation="vertical" tooltip />
          </section>

          <section :aria-label="t('nav.machines')">
            <div v-if="!collapsed" class="mb-0.5 flex h-6 items-center justify-between">
              <h2 class="px-2.5 text-xs font-medium text-dimmed">{{ t('nav.machines') }}</h2>
              <UTooltip v-if="can('admin')" :text="t('nav.addMachine')">
                <UButton to="/settings" icon="i-lucide-plus" size="xs" color="neutral" variant="ghost" :aria-label="t('nav.addMachine')" />
              </UTooltip>
            </div>
            <UNavigationMenu :collapsed="collapsed" :items="machines" orientation="vertical" tooltip>
              <template #machine-leading="{ item }">
                <span class="flex size-5 items-center justify-center">
                  <StatusDot :status="nodeStatus(String((item as { value?: string }).value))" />
                </span>
              </template>
            </UNavigationMenu>
          </section>
        </nav>

        <section v-if="admin.length" class="mt-auto" :aria-label="t('nav.groups.admin')">
          <UNavigationMenu v-model="adminOpen" :collapsed="collapsed" :items="admin" orientation="vertical" tooltip />
        </section>
      </template>

      <template #footer="{ collapsed }">
        <div class="flex w-full items-center gap-1" :class="collapsed ? 'flex-col' : ''">
          <UDropdownMenu :items="userMenu" :content="{ side: 'top', align: 'start' }" :ui="{ content: 'w-(--reka-dropdown-menu-trigger-width) min-w-48' }">
            <UButton
              color="neutral"
              variant="ghost"
              icon="i-lucide-circle-user"
              :label="collapsed ? undefined : (me?.username ?? t('account.title'))"
              :trailing-icon="collapsed ? undefined : 'i-lucide-chevrons-up-down'"
              :square="collapsed"
              :aria-label="t('nav.accountMenu')"
              class="min-w-0 flex-1 data-[state=open]:bg-elevated"
              :class="collapsed ? 'flex-none' : ''"
              :ui="{ label: 'truncate', trailingIcon: 'ms-auto text-dimmed' }"
            />
          </UDropdownMenu>
          <UColorModeButton />
        </div>
      </template>
    </UDashboardSidebar>

    <UDashboardSearch :groups="searchGroups" :placeholder="t('nav.searchPlaceholder')" />
    <QuickActionConfirm v-model="quickPending" />

    <slot />
  </UDashboardGroup>
</template>

