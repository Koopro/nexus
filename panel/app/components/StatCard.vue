<script setup lang="ts">
defineProps<{ title: string; icon: string; value: string; sub?: string }>()
</script>

<template>
  <UCard :ui="{ body: 'p-4 sm:p-4' }">
    <div class="flex items-start justify-between gap-3">
      <div class="min-w-0">
        <p class="text-sm text-muted">{{ title }}</p>
        <p class="mt-1 text-2xl font-semibold tabular-nums">{{ value }}</p>
        <p v-if="sub" class="mt-0.5 truncate text-xs text-muted">{{ sub }}</p>
      </div>
      <UIcon :name="icon" class="size-5 shrink-0 text-muted" />
    </div>
    <slot />
  </UCard>
</template>
