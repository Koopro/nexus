import type { CommandPaletteGroup, CommandPaletteItem } from '@nuxt/ui'

/** What Ctrl+K can do besides opening pages. Everything asks once before it runs. */
export interface QuickAction {
  title: string
  run: () => Promise<unknown>
  done: string
  to: string
}

export function useQuickActions() {
  const { t } = useI18n()
  const { can } = useMe()
  const { list } = useFleet()
  const { monitors } = useMonitors()
  const { plans } = useBackups()
  /** Picked in the palette, waiting for a yes. */
  const pending = ref<QuickAction | null>(null)

  const groups = computed<CommandPaletteGroup<CommandPaletteItem>[]>(() => {
    const out: CommandPaletteGroup<CommandPaletteItem>[] = [
      {
        id: 'monitors',
        label: t('uptime.title'),
        items: (monitors.value ?? []).map((m) => ({ label: m.name, suffix: monitorTarget(m), icon: typeIcon(m.type), to: `/monitors/${m.id}` })),
      },
      {
        id: 'backups',
        label: t('backups.title'),
        items: (plans.value ?? []).map((p) => ({ label: p.name, icon: 'i-lucide-archive', to: `/backups/${p.id}` })),
      },
    ]
    if (!can('operator')) return out
    const many = list.value.length > 1
    const act = (action: 'restart' | 'start' | 'stop', icon: string, s: (typeof list.value)[number], c: { id: string; name: string }) => {
      const title = t(`quick.${action}`, { name: c.name })
      const to = `/nodes/${s.node.id}/containers/${c.id}`
      const run = () => api(nodePath(s.node.id, `containers/${c.id}/${action}`), { method: 'POST' })
      return { label: title, suffix: many ? s.node.name : undefined, icon, onSelect: () => void (pending.value = { title, run, done: t(`quick.done.${action}`, { name: c.name }), to }) }
    }
    out.push({
      id: 'do',
      label: t('quick.title'),
      items: [
        ...(plans.value ?? []).map((p) => {
          const title = t('quick.backup', { name: p.name })
          const run = () => api(`/api/backups/${p.id}/run`, { method: 'POST' })
          return { label: title, icon: 'i-lucide-archive', onSelect: () => void (pending.value = { title, run, done: t('quick.done.backup', { name: p.name }), to: `/backups/${p.id}` }) }
        }),
        ...list.value.flatMap((s) =>
          (s.containers ?? []).flatMap((c) =>
            c.state === 'running' || c.state === 'restarting' ? [act('restart', 'i-lucide-rotate-ccw', s, c), act('stop', 'i-lucide-square', s, c)] : [act('start', 'i-lucide-play', s, c)],
          ),
        ),
      ],
    })
    return out
  })
  return { groups, pending }
}
