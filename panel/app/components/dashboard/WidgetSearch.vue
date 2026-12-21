<script setup lang="ts">
import type { SearchWidget } from '~/composables/useDashboard'

const props = defineProps<{ widget: SearchWidget; editing?: boolean }>()
const q = ref('')
const engine = computed(() => SEARCH_ENGINES[props.widget.engine] ?? { name: props.widget.engine, url: props.widget.engine })
function go() {
  const term = q.value.trim()
  if (!term || props.editing) return
  window.open(engine.value.url.replace('%s', encodeURIComponent(term)), '_blank', 'noopener')
  q.value = ''
}
</script>

<template>
  <form class="flex h-full items-center px-3" @submit.prevent="go">
    <UInput
      v-model="q"
      icon="i-lucide-search"
      size="xl"
      variant="none"
      class="w-full"
      :disabled="editing"
      :placeholder="$t('dashboard.search.placeholder', { engine: engine.name })"
      :aria-label="$t('dashboard.search.placeholder', { engine: engine.name })"
    />
  </form>
</template>
