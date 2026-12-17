<script setup lang="ts">
import type { NotesWidget } from '~/composables/useDashboard'

defineProps<{ widget: NotesWidget }>()
</script>

<template>
  <div class="flex h-full flex-col p-4">
    <h3 v-if="widget.title" class="text-xs font-medium tracking-wide text-muted uppercase">{{ widget.title }}</h3>
    <p class="mt-1 min-h-0 flex-1 overflow-y-auto text-sm whitespace-pre-wrap" :class="widget.text ? '' : 'text-dimmed'">
      {{ widget.text || $t('dashboard.notes.empty') }}
    </p>
  </div>
</template>
