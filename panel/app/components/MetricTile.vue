<script setup lang="ts">
defineProps<{ label: string; value: string; sub?: string; tone?: 'neutral' | 'warning' | 'error' }>()
</script>

<template>
  <section class="flex flex-col rounded-xl border border-default bg-default p-5">
    <p class="text-sm text-muted">{{ label }}</p>
    <p
      class="num mt-1 text-3xl font-semibold tracking-tight"
      :class="tone === 'error' ? 'text-error' : tone === 'warning' ? 'text-warning' : ''"
    >
      {{ value }}
    </p>
    <p v-if="sub" class="num mt-0.5 truncate text-sm text-dimmed">{{ sub }}</p>
    <div class="mt-auto pt-4"><slot /></div>
  </section>
</template>
