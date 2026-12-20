<script setup lang="ts">
import type { StackDetail } from '~/composables/docker'
import {
  StackLogDecoder, appendStackLogBuffer, selectStackLogs, stackLogLimits, stackLogSources,
  type StackLogLine, type StackLogSource,
} from '~/utils/stackLogs'

const props = defineProps<{ node: string; project: string; stack: StackDetail | null; available: boolean }>()
const open = defineModel<boolean>('open', { required: true })
const { t } = useI18n()

type Status = 'connecting' | 'open' | 'stopped' | 'ended' | 'unavailable' | 'limited' | 'expired'
type Output = StackLogLine & { sequence: number; source: string }
type Stream = { socket: WebSocket; input: StackLogDecoder }
const sources = computed(() => props.available ? stackLogSources(props.project, props.stack) : [])
const selected = ref<string[]>([])
const status = ref<Record<string, Status>>({})
const running = ref(false)
const sourceChanged = ref(false)
const output = shallowRef<Output[]>([])
const filter = ref('')
const follow = ref(true)
const clicked = ref(false)
const scroller = useTemplateRef<HTMLElement>('scroller')
const sockets = new Map<string, Stream>()
let lastSequence = 0
let pending: Output[] = []
let frame: number | null = null

const shown = computed(() => {
  const match = filter.value.trim().toLowerCase()
  return match ? output.value.filter(line => line.source.toLowerCase().includes(match)
    || line.text.toLowerCase().includes(match)) : output.value
})
const ready = computed(() => props.available && !running.value && !!selectStackLogs(sources.value, selected.value))
function toggle(id: string, on: boolean) {
  if (running.value || !sources.value.some(s => s.id === id)) return
  if (on && selected.value.length < stackLogLimits.sources && !selected.value.includes(id)) {
    selected.value = [...selected.value, id]
  } else if (!on) {
    selected.value = selected.value.filter(s => s !== id)
  }
}

function enqueue(source: string, lines: StackLogLine[]) {
  if (!lines.length) return
  pending = appendStackLogBuffer(pending, lines.map(line => ({ ...line, sequence: ++lastSequence, source })))
  if (frame !== null) return
  frame = requestAnimationFrame(() => {
    frame = null
    output.value = appendStackLogBuffer(output.value, pending)
    pending = []
    if (follow.value && !filter.value) nextTick(() => {
      if (scroller.value) scroller.value.scrollTop = scroller.value.scrollHeight
    })
  })
}
function clearOutput() {
  if (frame !== null) cancelAnimationFrame(frame)
  frame = null
  pending = []
  output.value = []
}
function abortSockets() {
  const all = [...sockets.entries()]
  sockets.clear()
  running.value = false
  for (const [id, stream] of all) {
    status.value[id] = 'stopped'
    stream.input.discard()
    stream.socket.close()
  }
}
function changed() {
  abortSockets()
  clearOutput()
  selected.value = []
  status.value = {}
  filter.value = ''
  sourceChanged.value = true
}
function hide() {
  if (document.visibilityState !== 'visible') abortSockets()
}
function disconnected(source: StackLogSource, stream: Stream, next: Status) {
  if (sockets.get(source.id) !== stream) return
  sockets.delete(source.id)
  status.value[source.id] = next
  enqueue(source.name, stream.input.finish())
  if (!sockets.size) running.value = false
  if (stream.socket.readyState < WebSocket.CLOSING) stream.socket.close()
}
function connect(source: StackLogSource) {
  const url = nodeWsUrl(props.node, `stacks/${encodeURIComponent(props.project)}/container-logs/${source.id}`)
  let socket: WebSocket
  try {
    socket = new WebSocket(url)
  } catch {
    status.value[source.id] = 'unavailable'
    return
  }
  const stream = { socket, input: new StackLogDecoder() }
  sockets.set(source.id, stream)
  status.value[source.id] = 'connecting'
  socket.binaryType = 'arraybuffer'
  socket.addEventListener('open', () => {
    if (sockets.get(source.id) === stream) status.value[source.id] = 'open'
  })
  socket.addEventListener('message', ({ data }) => {
    if (sockets.get(source.id) !== stream) return
    if (data instanceof ArrayBuffer) {
      enqueue(source.name, stream.input.read(data))
    } else if (data === 'nexus_log_dropped') {
      stream.input.discard()
      enqueue(source.name, [{ text: '', clipped: true }])
    } else if (data === 'nexus_log_budget' || data === 'nexus_log_error' || data === 'nexus_log_expired') {
      disconnected(source, stream, data === 'nexus_log_budget' ? 'limited' : data === 'nexus_log_expired' ? 'expired' : 'unavailable')
    }
  })
  socket.addEventListener('error', () => disconnected(source, stream, 'unavailable'))
  socket.addEventListener('close', () => disconnected(
    source, stream, status.value[source.id] === 'connecting' ? 'unavailable' : 'ended',
  ))
}
function start() {
  if (!ready.value || document.visibilityState !== 'visible') return
  const picks = selectStackLogs(sources.value, selected.value)
  if (!picks) return
  clearOutput()
  sourceChanged.value = false
  status.value = {}
  clicked.value = true
  for (const source of picks) connect(source)
  running.value = sockets.size > 0
}

watch([() => props.node, () => props.project], changed)
watch(sources, allowed => {
  if (selected.value.some(id => !allowed.some(s => s.id === id))) changed()
})
watch(open, on => { if (!on) { abortSockets(); clearOutput() } })
onMounted(() => {
  window.addEventListener('pagehide', abortSockets)
  document.addEventListener('visibilitychange', hide)
})
onBeforeUnmount(() => {
  window.removeEventListener('pagehide', abortSockets)
  document.removeEventListener('visibilitychange', hide)
  abortSockets()
  clearOutput()
})
</script>

<template>
  <UModal v-model:open="open" :title="t('stackLogs.title')" :description="t('stackLogs.description')" :ui="{ content: 'sm:max-w-4xl' }">
    <template #body>
      <div class="space-y-4">
        <UAlert v-if="sourceChanged" color="warning" variant="subtle" icon="i-lucide-circle-alert" :title="t('stackLogs.changed')" />
        <p v-if="!sources.length" class="rounded-lg border border-dashed border-default px-3 py-4 text-sm text-muted">{{ t('stackLogs.noSources') }}</p>
        <fieldset v-else class="space-y-2">
          <legend class="text-sm font-medium">{{ t('stackLogs.sources', { n: stackLogLimits.sources }) }}</legend>
          <div class="grid max-h-40 min-w-0 gap-2 overflow-auto sm:grid-cols-2">
            <div v-for="source in sources" :key="source.id" class="flex min-w-0 items-center gap-2 rounded-lg border border-default px-2.5 py-2">
              <UCheckbox
                :model-value="selected.includes(source.id)" :disabled="running || (!selected.includes(source.id) && selected.length >= stackLogLimits.sources)"
                :aria-label="source.name" class="min-w-0 flex-1"
                @update:model-value="(on: boolean | 'indeterminate') => toggle(source.id, on === true)"
              >
                <template #label><span class="break-all font-mono text-xs">{{ source.name }}</span></template>
              </UCheckbox>
              <UBadge v-if="status[source.id]" :color="status[source.id] === 'open' ? 'success' : 'neutral'" size="sm" variant="subtle" :label="t(`stackLogs.status.${status[source.id]}`)" />
            </div>
          </div>
        </fieldset>
        <div class="flex flex-wrap items-center justify-between gap-2">
          <UInput v-model="filter" icon="i-lucide-search" :maxlength="120" :placeholder="t('stackLogs.filter')" :aria-label="t('stackLogs.filter')" class="min-w-0 flex-1" />
          <UCheckbox v-model="follow" :label="t('stackLogs.follow')" />
        </div>
        <div ref="scroller" class="max-h-[45vh] min-h-28 overflow-auto rounded-lg border border-default bg-elevated/50 px-3 py-2" tabindex="0" role="region" :aria-label="t('stackLogs.output')">
          <p v-if="!shown.length" class="py-2 text-sm text-muted">{{ t(filter && output.length ? 'stackLogs.noMatches' : clicked ? 'stackLogs.waiting' : 'stackLogs.idle') }}</p>
          <ol v-else class="divide-y divide-default/70">
            <li v-for="line in shown" :key="line.sequence" class="min-w-0 py-1.5 font-mono text-xs sm:grid sm:grid-cols-[minmax(7rem,12rem)_1fr] sm:gap-3">
              <span class="block break-all font-semibold text-primary">{{ line.source }}</span>
              <span class="min-w-0 break-all whitespace-pre-wrap text-default">{{ line.text }}<span v-if="line.clipped" class="text-muted">{{ t('stackLogs.clipped') }}</span></span>
            </li>
          </ol>
        </div>
        <p class="text-xs text-muted">{{ t('stackLogs.scope', { n: stackLogLimits.lines }) }}</p>
      </div>
    </template>
    <template #footer>
      <div class="flex w-full flex-wrap justify-end gap-2">
        <UButton type="button" color="neutral" variant="ghost" :label="t('stackLogs.close')" @click="open = false" />
        <UButton v-if="running" type="button" icon="i-lucide-square" color="neutral" variant="outline" :label="t('stackLogs.stop')" @click="abortSockets" />
        <UButton v-else type="button" icon="i-lucide-play" :disabled="!ready" :label="t('stackLogs.start')" @click="start" />
      </div>
    </template>
  </UModal>
</template>
