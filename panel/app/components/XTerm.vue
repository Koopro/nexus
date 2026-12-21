<script setup lang="ts">
/**
 * Terminal over a WebSocket. Output arrives as binary frames; keystrokes go out as binary
 * frames and size changes as JSON text frames: {"type":"resize","cols":..,"rows":..}.
 */
import { Terminal } from '@xterm/xterm'
import { FitAddon } from '@xterm/addon-fit'

const props = withDefaults(
  defineProps<{ url: string; interactive?: boolean; autoConnect?: boolean; endText?: string }>(),
  { interactive: true, autoConnect: true, endText: 'disconnected' },
)
const status = ref<'idle' | 'connecting' | 'open' | 'closed' | 'error'>('idle')
const host = ref<HTMLElement>()
let term: Terminal | undefined
let fit: FitAddon | undefined
let ws: WebSocket | undefined
let observer: ResizeObserver | undefined
const encoder = new TextEncoder()

function sendResize() {
  if (ws?.readyState === WebSocket.OPEN && term && props.interactive) {
    ws.send(JSON.stringify({ type: 'resize', cols: term.cols, rows: term.rows }))
  }
}

function connect() {
  disconnect()
  if (!term) return
  term.reset()
  status.value = 'connecting'
  const sep = props.url.includes('?') ? '&' : '?'
  ws = new WebSocket(`${props.url}${sep}cols=${term.cols}&rows=${term.rows}`)
  ws.binaryType = 'arraybuffer'
  ws.onopen = () => {
    status.value = 'open'
    sendResize()
    if (props.interactive) term?.focus()
  }
  ws.onmessage = (e) => {
    term?.write(typeof e.data === 'string' ? e.data : new Uint8Array(e.data))
  }
  ws.onerror = () => {
    status.value = 'error'
  }
  ws.onclose = () => {
    if (status.value !== 'error') status.value = 'closed'
    term?.write(`\r\n\x1b[2m── ${props.endText} ──\x1b[0m\r\n`)
  }
}

function disconnect() {
  if (ws) {
    ws.onclose = null
    ws.close()
    ws = undefined
  }
}

onMounted(async () => {
  // xterm measures the font once, so wait for the bundled mono font first.
  await document.fonts?.load("13px 'Geist Mono Variable'").catch(() => {})
  term = new Terminal({
    cursorBlink: props.interactive,
    disableStdin: !props.interactive,
    convertEol: !props.interactive,
    fontFamily: "'Geist Mono Variable', ui-monospace, SFMono-Regular, Menlo, Consolas, monospace",
    fontSize: 13,
    scrollback: 10000,
    theme: { background: '#09090b', foreground: '#e4e4e7', cursor: '#10b981', selectionBackground: '#3f3f46' },
  })
  fit = new FitAddon()
  term.loadAddon(fit)
  term.open(host.value!)
  fit.fit()
  term.onData((d) => {
    if (props.interactive && ws?.readyState === WebSocket.OPEN) ws.send(encoder.encode(d))
  })
  term.onResize(sendResize)
  observer = new ResizeObserver(() => fit?.fit())
  observer.observe(host.value!)
  if (props.autoConnect) connect()
})

onBeforeUnmount(() => {
  observer?.disconnect()
  disconnect()
  term?.dispose()
})

watch(() => props.url, connect)
defineExpose({ connect, disconnect, clear: () => term?.clear() })
</script>

<template>
  <div class="flex h-full min-h-0 flex-col overflow-hidden rounded-xl border border-default bg-[#09090b] shadow-sm">
    <!-- The terminal is black in light mode too, so its buttons use the dark colors. -->
    <div class="dark flex items-center gap-2 border-b border-zinc-800 px-3 py-1.5 text-xs text-zinc-400">
      <span
        class="inline-block size-2 rounded-full"
        :class="{
          'bg-emerald-500': status === 'open',
          'bg-amber-500': status === 'connecting',
          'bg-zinc-500': status === 'closed' || status === 'idle',
          'bg-red-500': status === 'error',
        }"
      />
      <span>{{ $t(`node.term.${status === 'open' ? (interactive ? 'connected' : 'live') : status === 'closed' ? (interactive ? 'disconnected' : 'ended') : status}`) }}</span>
      <slot name="toolbar" />
      <UButton
        v-if="status !== 'open' && status !== 'connecting'"
        size="xs"
        color="neutral"
        variant="ghost"
        icon="i-lucide-refresh-cw"
        :label="status === 'idle' ? $t('node.term.connect') : $t('node.term.reconnect')"
        class="ml-auto"
        @click="connect"
      />
      <UButton v-else size="xs" color="neutral" variant="ghost" icon="i-lucide-unplug" :label="$t('node.term.disconnect')" class="ml-auto" @click="disconnect(); status = 'closed'" />
    </div>
    <div ref="host" class="min-h-0 flex-1 p-2" />
  </div>
</template>
