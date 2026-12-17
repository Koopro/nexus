<script setup lang="ts">
/**
 * An app's icon. Tries each source in turn (chosen icon, icon-set guess, favicon) through the
 * hub's icon cache, and falls back to the app's first letter on a tinted square.
 */
const props = withDefaults(defineProps<{ icon?: string; name: string; url?: string; size?: 'sm' | 'md' | 'lg' }>(), { size: 'md' })
const sources = computed(() => iconCandidates(props.icon, props.name, props.url ?? ''))
const tried = ref(0)
watch(sources, () => (tried.value = 0))
const src = computed(() => sources.value[tried.value])

const letter = computed(() => props.name.trim().charAt(0).toUpperCase() || '?')
// A stable hue per name, so the same app always gets the same letter tile.
const hue = computed(() => [...props.name].reduce((a, c) => (a * 31 + c.charCodeAt(0)) % 360, 7))
const box = computed(() => ({ sm: 'size-5 text-[10px]', md: 'size-10 text-base', lg: 'size-14 text-xl' })[props.size])
</script>

<template>
  <img v-if="src" :key="src" :src="src" alt="" :class="box" class="shrink-0 object-contain" loading="lazy" draggable="false" @error="tried++" />
  <span
    v-else
    :class="box"
    class="flex shrink-0 items-center justify-center rounded-[calc(var(--ui-radius)*1.5)] font-semibold text-white"
    :style="{ background: `oklch(0.62 0.13 ${hue})` }"
    aria-hidden="true"
  >{{ letter }}</span>
</template>
