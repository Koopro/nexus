<script setup lang="ts">
/** Recent check results as thin bars, newest on the right. Empty slots fill up from the left. */
const props = withDefaults(defineProps<{ beats: (Beat | string)[]; slots?: number; height?: string }>(), { slots: 50, height: 'h-6' })
const { t } = useI18n()

const cells = computed(() => {
  const recent = props.beats.slice(-props.slots)
  const pad = Array.from({ length: props.slots - recent.length }, () => null)
  return [...pad, ...recent]
})
function title(b: Beat | string | null) {
  if (b == null) return t('uptime.noData')
  if (typeof b === 'string') return t(`uptime.status.${b}`)
  const when = new Date(b[0] * 1000).toLocaleString(intlLocale())
  const st = t(`uptime.status.${['down', 'up', 'pending', 'maintenance'][b[1]] ?? 'unknown'}`)
  return b[1] === 1 && b[2] ? `${when} · ${st} · ${formatMs(b[2])}` : `${when} · ${st}`
}
const status = (b: Beat | string | null) => (b == null ? -1 : typeof b === 'string' ? b : b[1])
</script>

<template>
  <div class="flex items-stretch gap-[2px]" :class="height" role="img" :aria-label="t('uptime.recentChecks')">
    <span v-for="(b, i) in cells" :key="i" class="min-w-[2px] flex-1 rounded-[2px]" :class="beatClass(status(b))" :title="title(b)" />
  </div>
</template>
