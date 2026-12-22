<script setup lang="ts">
import type { PluginWidget } from '~/composables/useDashboard'

/** The summary values of one plugin connection, problems marked. */
const props = defineProps<{ widget: PluginWidget; editing?: boolean }>()
const { t } = useI18n()
const { summaries, watchNode } = usePluginSummaries()
watchNode(() => props.widget.node)

const answer = computed(() => summaries.value[props.widget.node])
const conn = computed(() => answer.value?.list?.find((c) => c.id === props.widget.connection))
const problem = computed(() => conn.value?.items.some((i) => i.alert === true) ?? false)
const failed = computed(() => conn.value?.error ?? answer.value?.error ?? null)
const tone = computed(() => (!answer.value ? 'loading' : failed.value || !conn.value ? 'idle' : problem.value ? 'warning' : 'ok'))
const shown = computed(() => conn.value?.items.slice(0, props.widget.h > 1 ? 6 : 2) ?? [])
</script>

<template>
  <component
    :is="editing ? 'div' : resolveComponent('NuxtLink')"
    :to="editing ? undefined : `/plugins/${encodeURIComponent(widget.node)}/${encodeURIComponent(widget.connection)}`"
    class="flex h-full flex-col p-4"
  >
    <div class="flex items-center gap-2">
      <UIcon :name="picon(conn?.icon)" class="size-4 shrink-0 text-muted" />
      <p class="min-w-0 flex-1 truncate text-sm font-semibold">{{ conn?.name ?? t('dashboard.types.plugin.name') }}</p>
      <StatusDot :status="tone" />
    </div>
    <p v-if="failed" class="mt-2 line-clamp-3 text-sm text-muted" :title="failed">{{ t('dashboard.plugin.failed') }}</p>
    <p v-else-if="answer && !conn" class="mt-2 text-sm text-muted">{{ t('dashboard.plugin.gone') }}</p>
    <p v-else-if="conn && !shown.length" class="mt-2 text-sm text-muted">{{ t('dashboard.plugin.noValues') }}</p>
    <dl v-else class="mt-2 min-h-0 flex-1 space-y-1 overflow-hidden text-sm">
      <div v-for="(i, k) in shown" :key="k" class="flex items-baseline justify-between gap-3">
        <dt class="truncate text-muted">{{ ptext(i.label) }}</dt>
        <dd class="num max-w-[60%] shrink-0 truncate font-medium" :class="i.alert ? 'text-warning' : ''">{{ pformat(i.value, i.format) }}</dd>
      </div>
    </dl>
  </component>
</template>
