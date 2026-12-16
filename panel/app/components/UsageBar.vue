<script setup lang="ts">
defineProps<{ label: string; value: number; detail?: string }>()
</script>

<template>
  <div class="space-y-1">
    <div class="flex items-baseline justify-between gap-2 text-sm">
      <span class="truncate text-muted">{{ label }}</span>
      <span class="shrink-0 tabular-nums">
        <span class="font-medium">{{ formatPercent(value) }}</span>
        <span v-if="detail" class="text-muted"> · {{ detail }}</span>
      </span>
    </div>
    <UProgress :model-value="Math.min(100, value)" :color="usageColor(value)" size="sm" />
  </div>
</template>
