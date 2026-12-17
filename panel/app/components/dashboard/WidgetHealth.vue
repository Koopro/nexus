<script setup lang="ts">
import type { HealthWidget } from '~/composables/useDashboard'

const props = defineProps<{ widget: HealthWidget; editing?: boolean }>()
const { t } = useI18n()
const { list, issues } = useFleet()
const { nodes } = useNodes()
const loading = computed(() => list.value.some((s) => s.loading))
const online = computed(() => list.value.filter((s) => s.system && !s.error).length)
const running = computed(() => list.value.reduce((a, s) => a + (s.containers?.filter((c) => c.state === 'running').length ?? 0), 0))
const errors = computed(() => issues.value.filter((i) => i.level === 'error').length)
const tone = computed(() => (loading.value ? 'loading' : errors.value ? 'error' : issues.value.length ? 'warning' : 'ok'))
const headline = computed(() => {
  if (loading.value) return t('overview.checking')
  if (errors.value) return t('overview.problems', errors.value)
  if (issues.value.length) return t('overview.watch', issues.value.length)
  return t('overview.allGood')
})
const shown = computed(() => issues.value.slice(0, Math.max(1, props.widget.h * 2 - 2)))
</script>

<template>
  <div class="flex h-full flex-col p-4">
    <div class="flex items-center gap-2.5">
      <StatusDot :status="tone" :live="true" />
      <p class="truncate font-semibold tracking-tight">{{ headline }}</p>
    </div>
    <p class="mt-0.5 truncate text-sm text-muted">
      {{ t('overview.online', { online, total: nodes.length }) }} · {{ t('overview.running', { n: running }, running) }}
    </p>
    <ul v-if="shown.length" class="mt-3 min-h-0 flex-1 space-y-1 overflow-hidden">
      <li v-for="(i, k) in shown" :key="k">
        <component :is="editing ? 'div' : resolveComponent('NuxtLink')" :to="editing ? undefined : i.to" class="-mx-2 flex items-center gap-2 rounded-md px-2 py-1 text-sm hover:bg-elevated">
          <UIcon :name="i.level === 'error' ? 'i-lucide-octagon-alert' : 'i-lucide-triangle-alert'" class="size-4 shrink-0" :class="i.level === 'error' ? 'text-error' : 'text-warning'" />
          <span class="truncate">{{ i.title }} <span class="text-muted">{{ t('overview.on', { name: i.nodeName }) }}</span></span>
        </component>
      </li>
    </ul>
  </div>
</template>
