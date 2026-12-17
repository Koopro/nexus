<script setup lang="ts">
import type { BookmarksWidget } from '~/composables/useDashboard'

defineProps<{ widget: BookmarksWidget; editing?: boolean }>()
</script>

<template>
  <div class="flex h-full flex-col p-4">
    <h3 class="text-xs font-medium tracking-wide text-muted uppercase">{{ widget.title }}</h3>
    <ul v-if="widget.links.length" class="mt-2 min-h-0 flex-1 space-y-0.5 overflow-y-auto">
      <li v-for="(l, i) in widget.links" :key="i">
        <component
          :is="editing ? 'div' : 'a'"
          :href="editing ? undefined : l.url"
          target="_blank"
          rel="noopener"
          class="-mx-2 flex items-center gap-2.5 rounded-md px-2 py-1.5 text-sm transition-colors hover:bg-elevated"
        >
          <AppIcon :icon="l.icon" :name="l.name" :url="l.url" size="sm" />
          <span class="truncate">{{ l.name }}</span>
        </component>
      </li>
    </ul>
    <p v-else class="mt-2 text-sm text-dimmed">{{ $t('dashboard.bookmarks.empty') }}</p>
  </div>
</template>
