<script setup lang="ts">
import type { ClockWidget } from '~/composables/useDashboard'

const props = defineProps<{ widget: ClockWidget }>()
const now = ref(new Date())
let timer: ReturnType<typeof setInterval> | undefined
onMounted(() => (timer = setInterval(() => (now.value = new Date()), 1000)))
onBeforeUnmount(() => clearInterval(timer))

const tz = computed(() => props.widget.timezone || undefined)
const time = computed(() =>
  now.value.toLocaleTimeString(intlLocale(), { hour: '2-digit', minute: '2-digit', second: props.widget.seconds ? '2-digit' : undefined, timeZone: tz.value }),
)
const date = computed(() => now.value.toLocaleDateString(intlLocale(), { weekday: 'long', day: 'numeric', month: 'long', timeZone: tz.value }))
const big = computed(() => props.widget.h > 1)
</script>

<template>
  <div class="flex h-full flex-col justify-center px-5" :class="widget.w === 1 ? 'items-center px-2 text-center' : ''">
    <p class="num font-semibold tracking-tight" :class="big ? 'text-5xl' : widget.w === 1 ? 'text-xl' : 'text-3xl'">{{ time }}</p>
    <p class="truncate text-sm text-muted" :class="big ? 'mt-1' : ''">{{ widget.label || date }}</p>
  </div>
</template>
