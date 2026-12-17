<script setup lang="ts">
import type { Job } from '~/composables/docker'

/** Follows a background task on a node and shows its log as it grows. */
const props = defineProps<{ node: string; job: string }>()
const emit = defineEmits<{ finished: [job: Job] }>()
const { t } = useI18n()

const info = ref<Job | null>(null)
const lines = ref<string[]>([])
const lost = ref(false)
const box = useTemplateRef('box')
let next = 0
let timer: ReturnType<typeof setTimeout> | undefined
let alive = true
let misses = 0

async function poll() {
  if (!alive) return
  try {
    const j = await api<Job>(nodePath(props.node, `jobs/${props.job}?from=${next}`))
    misses = 0
    info.value = j
    if (j.lines.length) {
      const stick = !box.value || box.value.scrollHeight - box.value.scrollTop - box.value.clientHeight < 40
      lines.value = [...lines.value, ...j.lines].slice(-3000)
      next = j.next
      if (stick) nextTick(() => box.value?.scrollTo({ top: box.value.scrollHeight }))
    }
    if (j.state !== 'running') {
      emit('finished', j)
      return
    }
  } catch {
    if (++misses > 10) {
      lost.value = true
      return
    }
  }
  timer = setTimeout(poll, 700)
}

watch(
  () => props.job,
  () => {
    clearTimeout(timer)
    lines.value = []
    info.value = null
    lost.value = false
    next = 0
    poll()
  },
  { immediate: true },
)
onBeforeUnmount(() => {
  alive = false
  clearTimeout(timer)
})
</script>

<template>
  <div class="space-y-3">
    <div class="flex items-center gap-2 text-sm">
      <UIcon
        :name="!info || info.state === 'running' ? 'i-lucide-loader-circle' : info.state === 'ok' ? 'i-lucide-circle-check' : 'i-lucide-circle-x'"
        class="size-4"
        :class="!info || info.state === 'running' ? 'animate-spin text-muted' : info.state === 'ok' ? 'text-success' : 'text-error'"
      />
      <span class="font-medium">{{ !info || info.state === 'running' ? t('docker.job.running') : info.state === 'ok' ? t('docker.job.ok') : t('docker.job.failed') }}</span>
    </div>
    <UAlert v-if="info?.error" color="error" variant="subtle" icon="i-lucide-circle-alert" :description="info.error" />
    <UAlert v-if="lost" color="warning" variant="subtle" icon="i-lucide-circle-help" :description="t('docker.job.lost')" />
    <pre
      ref="box"
      class="max-h-80 min-h-24 overflow-auto rounded-lg bg-zinc-950 p-3 font-mono text-xs leading-relaxed text-zinc-300"
    ><template v-for="(l, i) in lines" :key="i">{{ l }}
</template></pre>
  </div>
</template>
