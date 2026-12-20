<script setup lang="ts">
import type { AppWidget } from '~/composables/useDashboard'
import { LOCAL_LETTER_ICON } from '~/utils/homepageImport'

const props = defineProps<{ widget: AppWidget; status?: AppStatus; editing?: boolean }>()
const { t } = useI18n()
const wide = computed(() => props.widget.w > 1)
const dot = computed(() => (!props.widget.ping || !props.status ? null : props.status.up ? 'ok' : 'error'))
const tip = computed(() => {
  const s = props.status
  if (!s) return undefined
  return s.up ? t('dashboard.app.up', { ms: s.ms ?? 0 }) : t('dashboard.app.down', { why: s.error ?? `HTTP ${s.status}` })
})
</script>

<template>
  <component
    :is="editing ? 'div' : 'a'"
    :href="editing ? undefined : widget.url"
    target="_blank"
    :rel="widget.icon === LOCAL_LETTER_ICON ? 'noopener noreferrer' : 'noopener'"
    class="group relative flex h-full items-center gap-3 p-3 outline-primary focus-visible:outline-2 focus-visible:-outline-offset-2"
    :class="wide ? 'flex-row px-4' : 'flex-col justify-center text-center'"
  >
    <AppIcon :icon="widget.icon" :name="widget.name" :url="widget.url" :size="widget.h > 1 ? 'lg' : 'md'" class="transition-transform group-hover:scale-105" />
    <div class="min-w-0" :class="wide ? 'flex-1' : 'w-full'">
      <p class="truncate text-sm font-medium">{{ widget.name || t('dashboard.app.unnamed') }}</p>
      <p v-if="wide && widget.description" class="truncate text-xs text-muted">{{ widget.description }}</p>
    </div>
    <UTooltip v-if="dot" :text="tip">
      <span class="absolute top-2.5 right-2.5"><StatusDot :status="dot" :label="tip" /></span>
    </UTooltip>
  </component>
</template>
