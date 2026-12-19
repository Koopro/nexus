<script setup lang="ts">
const props = defineProps<{ monitorId: string; paused: boolean }>()
const { t } = useI18n()

type Measurement = {
  sampled_at: number
  active: number
  direct_play: number
  direct_stream: number
  transcode: number
  unknown: number
}
const data = ref<Measurement | null>(null)
const busy = ref(false)
const failure = ref<'unavailable' | 'wait' | null>(null)
const keys = ['active', 'direct_play', 'direct_stream', 'transcode'] as const
const sampleTime = computed(() => data.value
  ? new Date(data.value.sampled_at * 1000).toLocaleTimeString(intlLocale(), { hour: '2-digit', minute: '2-digit', second: '2-digit' })
  : '')

watch(() => props.paused, (paused) => {
  if (paused) {
    data.value = null
    failure.value = null
  }
})

async function measure() {
  if (busy.value || props.paused) return
  busy.value = true
  data.value = null
  failure.value = null
  try {
    const m = await api<Measurement>(`/api/monitors/${encodeURIComponent(props.monitorId)}/jellyfin-playback`, { method: 'POST' })
    if (!props.paused) data.value = m
  } catch (e) {
    if (!props.paused) failure.value = (e as { statusCode?: number }).statusCode === 429 ? 'wait' : 'unavailable'
  } finally {
    busy.value = false
  }
}
</script>

<template>
  <section class="rounded-xl border border-default px-4 py-4 sm:px-5" aria-labelledby="jellyfin-playback-title">
    <div class="flex flex-wrap items-start justify-between gap-3">
      <div class="min-w-0">
        <h2 id="jellyfin-playback-title" class="flex items-center gap-2 font-semibold">
          <UIcon name="i-lucide-play" class="size-4 shrink-0 text-muted" />
          {{ t('jellyfin.title') }}
        </h2>
        <p class="mt-1 text-sm text-muted">{{ t('jellyfin.description') }}</p>
      </div>
      <UButton
        color="neutral" variant="outline" size="sm" icon="i-lucide-refresh-cw"
        :label="t('jellyfin.measure')"
        :loading="busy" :disabled="paused" @click="measure"
      />
    </div>

    <div v-if="data" class="mt-4" aria-live="polite">
      <dl class="grid grid-cols-2 gap-2 sm:grid-cols-4">
        <div v-for="key in keys" :key="key" class="rounded-lg bg-elevated p-3">
          <dt class="text-xs text-muted">{{ t(`jellyfin.${key}`) }}</dt>
          <dd class="num mt-0.5 text-xl font-semibold">{{ data[key] }}</dd>
        </div>
      </dl>
      <p class="mt-2 text-xs text-muted">{{ t('jellyfin.measuredAt', { time: sampleTime }) }}</p>
      <p v-if="data.unknown" class="mt-1 text-xs text-muted">{{ t('jellyfin.unknown', { n: data.unknown }) }}</p>
    </div>
    <p v-else class="mt-3 text-sm text-muted" aria-live="polite">
      {{ t(`jellyfin.${paused ? 'paused' : busy ? 'busy' : failure ?? 'notMeasured'}`) }}
    </p>
  </section>
</template>
