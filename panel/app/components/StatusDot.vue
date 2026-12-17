<script setup lang="ts">
/** Small status light. `live` adds a slow pulse to show data is streaming. */
const props = withDefaults(defineProps<{ status: 'ok' | 'warning' | 'error' | 'idle' | 'loading'; live?: boolean; label?: string }>(), { live: false })
const color = computed(
  () =>
    ({ ok: 'bg-emerald-500', warning: 'bg-amber-500', error: 'bg-red-500', idle: 'bg-zinc-400 dark:bg-zinc-600', loading: 'bg-zinc-300 dark:bg-zinc-700' })[props.status],
)
</script>

<template>
  <span class="relative inline-flex size-2 shrink-0" role="img" :aria-label="label ?? $t(`status.${status}`)">
    <span v-if="live && status === 'ok'" class="nx-ping absolute inset-0 rounded-full" :class="color" />
    <span class="relative inline-flex size-2 rounded-full" :class="color" />
  </span>
</template>
