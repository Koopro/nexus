<script setup lang="ts">
/**
 * Guided "add a machine": the panel makes the machine's token, so the install command already
 * carries it and nothing has to be copied back from the Pi or NAS.
 */
import type { RemoteStatus } from '~/composables/types'

const props = defineProps<{ initialName?: string; initialUrl?: string; installed?: boolean; cancelable?: boolean }>()
const emit = defineEmits<{ added: [name: string]; cancel: [] }>()

const toast = useToast()
const { t } = useI18n()
const { nodes, refresh } = useNodes()

// What this hub can hand out: its installer and builds per CPU type (see scripts/install.sh).
const { data: dist } = useFetch<{ script: boolean; arches: string[]; source: boolean }>('/api/install', {
  server: false,
  default: () => ({ script: false, arches: [], source: false }),
})
const hubUrl = import.meta.client ? window.location.origin : ''
// Another machine cannot reach the hub as localhost.
const hubIsLocal = computed(() => /^https?:\/\/(localhost|127\.|\[::1\])/.test(hubUrl))

// Kept for the browser session, so leaving the page while the Pi builds doesn't lose the token
// that is already in the command.
const STORE = 'nexus-pending-agent'
const saved = import.meta.client ? JSON.parse(sessionStorage.getItem(STORE) ?? 'null') : null
const form = reactive({
  name: props.initialName ?? saved?.name ?? '',
  url: props.initialUrl ?? saved?.url ?? '',
  token: saved?.token ?? newAgentToken(),
})
const mode = ref<'new' | 'existing'>(props.installed ? 'existing' : 'new')
const existingToken = ref('')
watch(form, (f) => sessionStorage.setItem(STORE, JSON.stringify(f)), { deep: true })

// The hub expects a machine with this token, which reports in when its install is done
// (POST /api/join). So nobody has to find and type its address.
const invited = ref(false)
const inviteFailed = ref(false)
const byHand = ref(!!props.initialUrl)
let known: Set<string> | null = null
let timer: ReturnType<typeof setTimeout> | undefined
async function invite() {
  try {
    await api('/api/nodes/invite', { method: 'POST', body: { token: form.token } })
    sessionStorage.setItem(STORE, JSON.stringify(form))
    invited.value = true
  } catch {
    inviteFailed.value = true
    byHand.value = true
  }
}
async function watchForIt() {
  clearTimeout(timer)
  if (document.visibilityState === 'visible') await refresh().catch(() => {})
  known ??= new Set(nodes.value.map((n) => n.id))
  const fresh = nodes.value.find((n) => !known!.has(n.id))
  if (fresh) {
    connectedAs(fresh.name)
    return
  }
  timer = setTimeout(watchForIt, 4000)
}
watch(
  () => mode.value === 'new' && dist.value.script,
  (on) => {
    clearTimeout(timer)
    if (!on) return
    if (!invited.value) invite()
    watchForIt()
  },
  { immediate: true },
)
onBeforeUnmount(() => clearTimeout(timer))
function connectedAs(name: string) {
  clearTimeout(timer)
  toast.add({ title: t('install.connected', { name }), color: 'success', icon: 'i-lucide-circle-check' })
  sessionStorage.removeItem(STORE)
  Object.assign(form, { name: '', url: '', token: newAgentToken() })
  existingToken.value = ''
  emit('added', name)
  // Ready for the next machine if the form stays open.
  known = new Set(nodes.value.map((n) => n.id))
  invited.value = false
  if (mode.value === 'new' && dist.value.script) {
    invite()
    timer = setTimeout(watchForIt, 4000)
  }
}

// Name and address are only needed when the machine can't report in by itself.
const showForm = computed(() => mode.value === 'existing' || !dist.value.script || byHand.value)

const busy = ref(false)
const error = ref<string | null>(null)

const host = computed(() => form.url.trim().replace(/^https?:\/\//, '').replace(/[:/].*$/, '') || 'ADDRESS')

function normalizedUrl() {
  const u = form.url.trim()
  if (!u) return u
  const withScheme = /^https?:\/\//.test(u) ? u : `http://${u}`
  return /:\d+(\/|$)/.test(withScheme.replace(/^https?:\/\//, '')) ? withScheme : `${withScheme.replace(/\/$/, '')}:8790`
}

// A rented server can't reach a hub at home, except through Tailscale. The installer then comes
// from the release, joins the private network first and gets the rest from this hub.
const place = ref<'home' | 'away'>('home')
const { data: remote, refresh: loadRemote } = useFetch<RemoteStatus>('/api/nodes/local/remote', { server: false })
watch(place, (p) => p === 'away' && loadRemote())
watch(remote, (r) => r?.away && (place.value = 'away'))
const awayReady = computed(() => remote.value?.step === 'on' && !remote.value.blocked && !!remote.value.ip)
// Opened through Tailscale, the panel's own address means nothing to a machine at home.
const homeHub = computed(() =>
  /^https?:\/\/(100\.|[^/]+\.ts\.net)/.test(hubUrl) && remote.value?.lan ? `http://${remote.value.lan}:${remote.value.port}` : hubUrl,
)
const awayHub = computed(() => `http://${remote.value?.ip}:${remote.value?.port}`)

const oneLiner = computed(() =>
  place.value === 'away'
    ? `curl -fsSL https://github.com/Koopro/nexus/releases/latest/download/install.sh | sudo NEXUS_TAILSCALE=yes NEXUS_FROM=${awayHub.value} NEXUS_AGENT_TOKEN=${form.token} sh -s agent`
    : `curl -fsSL ${homeHub.value}/install.sh | sudo NEXUS_FROM=${homeHub.value} NEXUS_AGENT_TOKEN=${form.token} sh -s agent`,
)

// Without the installer on the hub (built by hand, or pnpm dev): copy the source and build there.
// git archive packs only the source, not agent/target or node_modules (gigabytes).
const copyCmd = computed(() => [`git -C Nexus archive -o nexus.tar HEAD`, `scp nexus.tar USER@${host.value}:~/`].join('\n'))
const installCmd = computed(() =>
  [
    'mkdir -p ~/Nexus && tar -xf ~/nexus.tar -C ~/Nexus && cd ~/Nexus',
    'command -v cc >/dev/null || sudo apt-get install -y build-essential curl',
    "command -v cargo >/dev/null || curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y",
    '. "$HOME/.cargo/env"',
    '(cd agent && cargo build --release)',
    `sudo NEXUS_AGENT_TOKEN=${form.token} ./scripts/install.sh agent`,
  ].join('\n'),
)

const copied = ref<string | null>(null)
async function copy(which: string, text: string) {
  if (await copyText(text)) {
    copied.value = which
    setTimeout(() => (copied.value = null), 1500)
  } else {
    toast.add({ title: t('install.copyFailed'), description: t('install.copyByHand'), color: 'warning' })
  }
}

async function connect() {
  busy.value = true
  error.value = null
  const name = form.name.trim()
  try {
    await api('/api/nodes', {
      method: 'POST',
      body: { name, url: normalizedUrl(), token: mode.value === 'new' ? form.token : existingToken.value.trim() },
    })
    await refresh()
    connectedAs(name)
  } catch (e) {
    const msg = apiError(e)
    error.value = /could not reach/i.test(msg)
      ? `${msg}. ${t('install.unreachableHint')}`
      : msg
  } finally {
    busy.value = false
  }
}
</script>

<template>
  <div>
    <UTabs
      v-model="mode"
      :items="[
        { label: $t('install.tabNew'), value: 'new' },
        { label: $t('install.tabExisting'), value: 'existing' },
      ]"
      :content="false"
      size="sm"
      class="w-full"
    />

    <form class="mt-5 space-y-5" @submit.prevent="connect">
      <div v-if="mode === 'new' && dist.script && !remote?.away" class="grid grid-cols-2 gap-2" role="group" :aria-label="$t('install.where')">
        <UButton
          v-for="p in (['home', 'away'] as const)"
          :key="p"
          block
          color="neutral"
          :variant="place === p ? 'subtle' : 'outline'"
          :aria-pressed="place === p"
          :icon="p === 'home' ? 'i-lucide-house' : 'i-lucide-globe'"
          :label="$t(`install.${p}`)"
          @click="place = p"
        />
      </div>
      <div v-if="mode === 'new' && dist.script && place === 'away' && !awayReady" class="text-sm">
        <p>{{ $t('install.awayFirst') }}</p>
        <UButton class="mt-3" to="/remote" :label="$t('install.awaySetup')" trailing-icon="i-lucide-arrow-right" />
      </div>
      <ol v-else-if="mode === 'new' && dist.script" class="space-y-4 text-sm">
        <li>
          <p><span class="num mr-1.5 text-muted">1</span>{{ $t('install.runThis') }}</p>
          <div class="mt-1.5 flex items-start gap-1 rounded-lg bg-elevated px-3 py-2">
            <pre class="min-w-0 flex-1 overflow-x-auto font-mono text-xs leading-5">{{ oneLiner }}</pre>
            <UButton size="xs" color="neutral" variant="ghost" :icon="copied === 'one' ? 'i-lucide-check' : 'i-lucide-copy'" :aria-label="$t('install.copyCommand')" @click="copy('one', oneLiner)" />
          </div>
          <UAlert v-if="hubIsLocal && place === 'home'" class="mt-2" color="warning" variant="subtle" icon="i-lucide-triangle-alert" :title="$t('install.localHub')" />
          <p v-if="place === 'away'" class="mt-2">{{ $t('install.awayNote') }}</p>
          <p v-else class="mt-1 text-xs text-muted">
            {{ $t('install.oneLinerNote') }}
            <template v-if="dist.arches.length">{{ $t('install.readyBuilds', { arches: dist.arches.join(', ') }) }}</template>
            {{ dist.source ? $t('install.otherBuilt') : $t('install.otherUnsupported') }}
            {{ $t('install.tokenKept') }}
          </p>
        </li>
        <li>
          <details class="text-muted">
            <summary class="cursor-pointer text-default">{{ $t('install.howTerminal') }}</summary>
            <p class="mt-1.5">{{ $t('install.howTerminalText') }}</p>
          </details>
        </li>
        <li v-if="invited" class="flex items-center gap-2" role="status">
          <UIcon name="i-lucide-loader-circle" class="size-4 shrink-0 animate-spin text-muted" />{{ $t('install.waiting') }}
        </li>
        <li v-if="inviteFailed" class="text-muted">{{ $t('install.inviteFailed') }}</li>
        <li v-else-if="!byHand">
          <UButton color="neutral" variant="link" size="sm" class="px-0" :label="$t('install.byHand')" @click="byHand = true" />
        </li>
      </ol>

      <ol v-else-if="mode === 'new'" class="space-y-4 text-sm">
        <li>
          <p><span class="num mr-1.5 text-muted">1</span>{{ $t('install.manualCopy') }}</p>
          <div class="mt-1.5 flex items-start gap-1 rounded-lg bg-elevated px-3 py-2">
            <pre class="min-w-0 flex-1 overflow-x-auto font-mono text-xs leading-5">{{ copyCmd }}</pre>
            <UButton size="xs" color="neutral" variant="ghost" :icon="copied === 'scp' ? 'i-lucide-check' : 'i-lucide-copy'" :aria-label="$t('install.copyCommand')" @click="copy('scp', copyCmd)" />
          </div>
          <p class="mt-1 text-xs text-muted">{{ $t('install.manualCopyNote') }}</p>
        </li>
        <li>
          <p><span class="num mr-1.5 text-muted">2</span>{{ $t('install.manualBuild') }}</p>
          <div class="mt-1.5 flex items-start gap-1 rounded-lg bg-elevated px-3 py-2">
            <pre class="min-w-0 flex-1 overflow-x-auto font-mono text-xs leading-5">{{ installCmd }}</pre>
            <UButton size="xs" color="neutral" variant="ghost" :icon="copied === 'install' ? 'i-lucide-check' : 'i-lucide-copy'" :aria-label="$t('install.copyCommand')" @click="copy('install', installCmd)" />
          </div>
          <p class="mt-1 text-xs text-muted">{{ $t('install.manualBuildNote') }} {{ $t('install.tokenKept') }}</p>
        </li>
        <li>
          <p><span class="num mr-1.5 text-muted">3</span>{{ $t('install.whenRunning') }}</p>
        </li>
      </ol>

      <UFormField v-else :label="$t('install.token')" :hint="$t('install.tokenHint')" :ui="{ hint: 'font-mono text-xs' }">
        <UInput v-model="existingToken" type="password" :placeholder="$t('install.tokenPlaceholder')" class="w-full font-mono" />
      </UFormField>

      <div v-if="showForm" class="grid gap-4 sm:grid-cols-2">
        <UFormField :label="$t('install.name')">
          <UInput v-model="form.name" placeholder="Raspberry Pi" class="w-full" />
        </UFormField>
        <UFormField :label="$t('install.address')" :hint="form.url.trim() ? normalizedUrl() : $t('install.addressHint')" :ui="{ hint: 'font-mono text-xs' }">
          <UInput v-model="form.url" placeholder="192.168.1.50" class="w-full font-mono" />
        </UFormField>
      </div>

      <UAlert v-if="error" color="error" variant="subtle" :title="error" icon="i-lucide-circle-alert" />
      <div class="flex gap-2">
        <UButton
          v-if="showForm"
          type="submit"
          :loading="busy"
          :disabled="!form.name.trim() || !form.url.trim() || (mode === 'existing' && !existingToken.trim())"
          :label="busy ? $t('install.testing') : $t('install.connect')"
        />
        <UButton v-if="cancelable" color="neutral" variant="ghost" :label="$t('common.cancel')" @click="emit('cancel')" />
      </div>
    </form>
  </div>
</template>
