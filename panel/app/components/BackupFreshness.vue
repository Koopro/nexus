<script setup lang="ts">
const props = defineProps<{
  status: ReturnType<typeof backupFreshness>
  lastSuccess?: number | null
}>()
const { t } = useI18n()
const color = computed(() => props.status === 'current' ? 'success' : props.status === 'unknown' ? 'neutral' : 'warning')
</script>

<template>
  <div v-if="status !== 'off'" class="my-1 flex flex-wrap items-center gap-x-2 gap-y-1">
    <UBadge size="sm" :color="color" variant="subtle">{{ t(`backups.freshness.${status}`) }}</UBadge>
    <span v-if="lastSuccess != null && status !== 'unknown'" class="text-xs text-muted">
      {{ t('backups.freshness.last', { when: relativeTime(lastSuccess * 1000) }) }}
    </span>
  </div>
</template>
