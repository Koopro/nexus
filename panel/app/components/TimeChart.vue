<script setup lang="ts">
/** Small line chart for live history, with a hover crosshair and tooltip. One y-axis. */
interface Series {
  label: string
  values: number[]
  color: string
}
const props = defineProps<{
  times: number[]
  series: Series[]
  format: (v: number) => string
  /** Fixed y-axis max (e.g. 100 for percentages). Otherwise scales to the data. */
  max?: number
  height?: number
}>()

const W = 600
const H = computed(() => props.height ?? 120)
const yMax = computed(() => {
  if (props.max) return props.max
  const m = Math.max(0, ...props.series.flatMap((s) => s.values))
  return m > 0 ? m * 1.15 : 1
})

function x(i: number, n: number) {
  return n <= 1 ? W : (i / (n - 1)) * W
}
function y(v: number) {
  return H.value - 2 - (Math.min(v, yMax.value) / yMax.value) * (H.value - 4)
}
function path(values: number[]) {
  return values.map((v, i) => `${i ? 'L' : 'M'}${x(i, values.length).toFixed(1)},${y(v).toFixed(1)}`).join('')
}
function area(values: number[]) {
  if (!values.length) return ''
  return `${path(values)}L${W},${H.value}L0,${H.value}Z`
}

const hover = ref<number | null>(null)
const el = ref<HTMLElement>()
function onMove(e: PointerEvent) {
  const rect = el.value!.getBoundingClientRect()
  const n = props.times.length
  if (!n) return
  const frac = Math.min(1, Math.max(0, (e.clientX - rect.left) / rect.width))
  hover.value = Math.round(frac * (n - 1))
}
const hoverLeft = computed(() => (hover.value == null ? 0 : (x(hover.value, props.times.length) / W) * 100))
function clock(t: number) {
  return new Date(t * 1000).toLocaleTimeString(intlLocale(), { hour: '2-digit', minute: '2-digit', second: '2-digit' })
}
</script>

<template>
  <div>
    <div v-if="series.length > 1" class="mb-2 flex gap-4 text-xs text-muted" aria-hidden="true">
      <span v-for="s in series" :key="s.label" class="flex items-center gap-1.5">
        <span class="inline-block h-0.5 w-3 rounded" :style="{ background: s.color }" />
        {{ s.label }}
      </span>
    </div>
    <div
      ref="el"
      class="relative"
      :style="{ height: `${H}px` }"
      @pointermove="onMove"
      @pointerleave="hover = null"
    >
      <svg :viewBox="`0 0 ${W} ${H}`" preserveAspectRatio="none" class="absolute inset-0 size-full overflow-visible">
        <line
          v-for="g in [0.5]"
          :key="g"
          x1="0"
          :x2="W"
          :y1="H * g"
          :y2="H * g"
          class="stroke-(--ui-border)"
          stroke-dasharray="3 4"
          vector-effect="non-scaling-stroke"
        />
        <line x1="0" :x2="W" :y1="H - 0.5" :y2="H - 0.5" class="stroke-(--ui-border)" vector-effect="non-scaling-stroke" />
        <template v-for="s in series" :key="s.label">
          <path v-if="series.length === 1" :d="area(s.values)" :fill="s.color" opacity="0.12" />
          <path
            :d="path(s.values)"
            fill="none"
            :stroke="s.color"
            stroke-width="2"
            stroke-linejoin="round"
            stroke-linecap="round"
            vector-effect="non-scaling-stroke"
          />
        </template>
      </svg>
      <span v-if="!max" class="num pointer-events-none absolute -top-0.5 right-0 text-[10px] text-dimmed">{{ format(yMax) }}</span>
      <template v-if="hover != null && times.length">
        <div class="pointer-events-none absolute inset-y-0 w-px bg-(--ui-border-accented)" :style="{ left: `${hoverLeft}%` }" />
        <div
          class="pointer-events-none absolute top-1 z-10 rounded-md border border-default bg-default px-2 py-1 text-xs shadow-sm whitespace-nowrap"
          :style="hoverLeft > 60 ? { right: `${100 - hoverLeft + 1}%` } : { left: `${hoverLeft + 1}%` }"
        >
          <div class="text-muted">{{ clock(times[hover]!) }}</div>
          <div v-for="s in series" :key="s.label" class="flex items-center gap-1.5 tabular-nums">
            <span class="inline-block size-2 rounded-full" :style="{ background: s.color }" />
            <span v-if="series.length > 1" class="text-muted">{{ s.label }}</span>
            <span class="font-medium">{{ format(s.values[hover] ?? 0) }}</span>
          </div>
        </div>
      </template>
      <div v-if="!times.length" class="absolute inset-0 flex items-center justify-center text-xs text-muted">
        Collecting data…
      </div>
    </div>
  </div>
</template>
