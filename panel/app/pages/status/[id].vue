<script setup lang="ts">
/** Public status page. No sign-in; the hub returns only names, states and percentages. */
definePageMeta({ layout: false, public: true })
const { t } = useI18n()
const route = useRoute()

interface PublicStatus {
  title: string
  description: string
  status: 'operational' | 'degraded' | 'outage' | 'maintenance'
  monitors: { name: string; status: MonitorStatus; uptime_24h: number | null; uptime_30d: number | null; days: (number | null)[]; recent: string[] }[]
  maintenance: { title: string; ends_at: number | null }[]
  updated: number
}
const { data, error } = usePolling(() => $fetch<PublicStatus>(`/api/public/status/${encodeURIComponent(String(route.params.id))}`), 30000)
watch(data, (d) => d && useHead({ title: d.title }))

const banner = computed(
  () =>
    ({
      operational: { icon: 'i-lucide-circle-check', cls: 'bg-emerald-500/10 text-emerald-700 dark:text-emerald-400' },
      degraded: { icon: 'i-lucide-triangle-alert', cls: 'bg-amber-500/10 text-amber-700 dark:text-amber-400' },
      outage: { icon: 'i-lucide-octagon-alert', cls: 'bg-red-500/10 text-red-700 dark:text-red-400' },
      maintenance: { icon: 'i-lucide-wrench', cls: 'bg-sky-500/10 text-sky-700 dark:text-sky-400' },
    })[data.value?.status ?? 'operational'],
)
function dayClass(p: number | null) {
  if (p == null) return 'bg-zinc-200 dark:bg-zinc-800'
  if (p >= 99.5) return 'bg-emerald-500'
  if (p >= 95) return 'bg-amber-500'
  return 'bg-red-500'
}
function dayTitle(i: number, p: number | null) {
  const d = new Date(Date.now() - (29 - i) * 86400000).toLocaleDateString(intlLocale(), { dateStyle: 'medium' })
  return p == null ? `${d} · ${t('uptime.noData')}` : `${d} · ${formatUptimePct(p)}`
}
const fmtTime = (u: number) => new Date(u * 1000).toLocaleString(intlLocale(), { dateStyle: 'medium', timeStyle: 'short' })
</script>

<template>
  <div class="min-h-dvh bg-default">
    <main class="mx-auto max-w-3xl px-4 py-10 sm:py-16">
      <div v-if="error && !data" class="py-24 text-center">
        <UIcon name="i-lucide-radio-tower" class="size-8 text-dimmed" />
        <p class="mt-3 font-medium">{{ t('uptime.public.notFound') }}</p>
      </div>
      <template v-else-if="data">
        <header>
          <h1 class="text-3xl font-semibold tracking-tight text-balance">{{ data.title }}</h1>
          <p v-if="data.description" class="mt-2 whitespace-pre-line text-muted">{{ data.description }}</p>
        </header>

        <div class="mt-8 flex items-center gap-3 rounded-xl px-5 py-4 font-medium" :class="banner.cls">
          <UIcon :name="banner.icon" class="size-5 shrink-0" />
          {{ t(`uptime.public.${data.status}`) }}
        </div>

        <div v-for="w in data.maintenance" :key="w.title" class="mt-3 flex items-center gap-3 rounded-xl border border-default px-5 py-3 text-sm">
          <UIcon name="i-lucide-wrench" class="size-4 shrink-0 text-sky-500" />
          <span class="flex-1">{{ w.title }}</span>
          <span v-if="w.ends_at" class="text-muted">{{ t('uptime.maintenance.until', { time: fmtTime(w.ends_at) }) }}</span>
        </div>

        <ul class="mt-8 divide-y divide-default rounded-xl border border-default">
          <li v-for="m in data.monitors" :key="m.name" class="px-5 py-4">
            <div class="flex items-center gap-3">
              <StatusDot :status="statusTone(m.status)" :label="t(`uptime.status.${m.status}`)" />
              <span class="flex-1 font-medium">{{ m.name }}</span>
              <span class="num text-sm text-muted" :title="t('uptime.uptime30d')">{{ formatUptimePct(m.uptime_30d) }}</span>
            </div>
            <div class="mt-3 flex h-7 gap-[3px]" role="img" :aria-label="t('uptime.public.last30')">
              <span v-for="(p, i) in m.days" :key="i" class="flex-1 rounded-[2px]" :class="dayClass(p)" :title="dayTitle(i, p)" />
            </div>
            <div class="mt-1 flex justify-between text-[11px] text-dimmed">
              <span>{{ t('uptime.public.daysAgo', { n: 30 }) }}</span>
              <span>{{ t('uptime.public.today') }}</span>
            </div>
          </li>
        </ul>

        <footer class="mt-8 flex items-center justify-between text-xs text-dimmed">
          <span>{{ t('uptime.public.updated', { time: fmtTime(data.updated) }) }}</span>
          <span class="flex items-center gap-2">
            <LanguageSwitch />
            <span class="flex items-center gap-1.5"><img src="/favicon.svg" alt="" class="size-3.5" /> Nexus</span>
          </span>
        </footer>
      </template>
    </main>
  </div>
</template>
