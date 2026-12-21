<script setup lang="ts">
/** A labeled number with a thin bar. Neutral until it needs attention. */
const props = defineProps<{ label: string; value: number; detail?: string; size?: 'sm' | 'lg' }>()
const color = computed(() => usageColor(props.value))
</script>

<template>
  <div class="min-w-0">
    <div class="flex items-baseline justify-between gap-2">
      <span class="truncate text-xs text-muted">{{ label }}</span>
      <span class="num shrink-0 font-medium" :class="[size === 'lg' ? 'text-base' : 'text-sm', color === 'error' ? 'text-error' : color === 'warning' ? 'text-warning' : '']">
        {{ formatPercent(Math.floor(value)) }}
      </span>
    </div>
    <div class="mt-1.5 h-1 overflow-hidden rounded-full bg-accented/60">
      <div
        class="h-full rounded-full transition-[width] duration-700 ease-out"
        :class="color === 'error' ? 'bg-error' : color === 'warning' ? 'bg-warning' : 'bg-inverted/70'"
        :style="{ width: `${Math.min(100, Math.max(0, value))}%` }"
      />
    </div>
    <p v-if="detail" class="num mt-1 truncate text-xs text-dimmed">{{ detail }}</p>
  </div>
</template>
