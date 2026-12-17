<script setup lang="ts">
import type { ContainersWidget } from '~/composables/useDashboard'

const props = defineProps<{ widget: ContainersWidget; editing?: boolean }>()
const { t } = useI18n()
const { list } = useFleet()
const scope = computed(() => (props.widget.node ? list.value.filter((s) => s.node.id === props.widget.node) : list.value))
const all = computed(() => scope.value.flatMap((s) => (s.containers ?? []).map((c) => ({ c, node: s.node }))))
const running = computed(() => all.value.filter((x) => x.c.state === 'running').length)
// Problems first, then the rest by name.
const rows = computed(() =>
  [...all.value].sort((a, b) => rank(a.c) - rank(b.c) || a.c.name.localeCompare(b.c.name)),
)
function rank(c: (typeof all.value)[number]['c']) {
  const h = containerHealth(c)
  return h === 'failed' ? 0 : h === 'unhealthy' ? 1 : h === 'ok' ? 2 : 3
}
function dot(c: (typeof all.value)[number]['c']) {
  const h = containerHealth(c)
  return h === 'ok' ? 'ok' : h === 'failed' ? 'error' : h === 'unhealthy' || h === 'paused' ? 'warning' : 'idle'
}
const title = computed(() => (props.widget.node ? (scope.value[0]?.node.name ?? props.widget.node) : t('dashboard.containers.all')))
</script>

<template>
  <div class="flex h-full flex-col p-4">
    <div class="flex items-baseline justify-between gap-2">
      <h3 class="truncate text-xs font-medium tracking-wide text-muted uppercase">{{ t('nav.containers') }} · {{ title }}</h3>
      <span class="num shrink-0 text-xs text-muted">{{ t('dashboard.containers.running', { running, total: all.length }) }}</span>
    </div>
    <ul class="nx-fade-bottom mt-2 min-h-0 flex-1 space-y-0.5 overflow-y-auto pb-4">
      <li v-for="x in rows" :key="x.node.id + x.c.id">
        <component
          :is="editing ? 'div' : resolveComponent('NuxtLink')"
          :to="editing ? undefined : `/nodes/${x.node.id}/containers/${x.c.id}`"
          class="-mx-2 flex items-center gap-2 rounded-md px-2 py-1 text-sm hover:bg-elevated"
        >
          <StatusDot :status="dot(x.c)" :label="x.c.state" />
          <span class="min-w-0 flex-1 truncate">{{ x.c.compose_service ?? x.c.name }}</span>
          <span v-if="!widget.node && list.length > 1" class="truncate text-xs text-dimmed">{{ x.node.name }}</span>
        </component>
      </li>
      <li v-if="!all.length" class="text-sm text-dimmed">{{ t('dashboard.containers.none') }}</li>
    </ul>
  </div>
</template>
