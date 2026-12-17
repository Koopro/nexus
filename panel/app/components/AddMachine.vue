<script setup lang="ts">
/**
 * Guided "add a machine": the panel makes the machine's token, so the install command already
 * carries it and nothing has to be copied back from the Pi or NAS.
 */
const props = defineProps<{ initialName?: string; initialUrl?: string; installed?: boolean; cancelable?: boolean }>()
const emit = defineEmits<{ added: [name: string]; cancel: [] }>()

const toast = useToast()
const { t } = useI18n()
const { refresh } = useNodes()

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

const busy = ref(false)
const error = ref<string | null>(null)

const host = computed(() => form.url.trim().replace(/^https?:\/\//, '').replace(/[:/].*$/, '') || 'ADDRESS')

function normalizedUrl() {
  const u = form.url.trim()
  if (!u) return u
  const withScheme = /^https?:\/\//.test(u) ? u : `http://${u}`
  return /:\d+(\/|$)/.test(withScheme.replace(/^https?:\/\//, '')) ? withScheme : `${withScheme.replace(/\/$/, '')}:8790`
}

const oneLiner = computed(
  () => `curl -fsSL ${hubUrl}/install.sh | sudo NEXUS_FROM=${hubUrl} NEXUS_AGENT_TOKEN=${form.token} sh -s agent`,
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
    toast.add({ title: t('install.connected', { name }), color: 'success', icon: 'i-lucide-circle-check' })
    sessionStorage.removeItem(STORE)
    Object.assign(form, { name: '', url: '', token: newAgentToken() })
    existingToken.value = ''
    await refresh()
    emit('added', name)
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
      <div class="grid gap-4 sm:grid-cols-2">
        <UFormField :label="$t('install.name')">
          <UInput v-model="form.name" placeholder="Raspberry Pi" class="w-full" />
        </UFormField>
        <UFormField :label="$t('install.address')" :hint="form.url.trim() ? normalizedUrl() : $t('install.addressHint')" :ui="{ hint: 'font-mono text-xs' }">
          <UInput v-model="form.url" placeholder="192.168.1.50" class="w-full font-mono" />
        </UFormField>
      </div>

      <ol v-if="mode === 'new' && dist.script" class="space-y-4 text-sm">
        <li>
          <p><span class="num mr-1.5 text-muted">1</span>{{ $t('install.runThis') }}</p>
          <div class="mt-1.5 flex items-start gap-1 rounded-lg bg-elevated px-3 py-2">
            <pre class="min-w-0 flex-1 overflow-x-auto font-mono text-xs leading-5">{{ oneLiner }}</pre>
            <UButton size="xs" color="neutral" variant="ghost" :icon="copied === 'one' ? 'i-lucide-check' : 'i-lucide-copy'" :aria-label="$t('install.copyCommand')" @click="copy('one', oneLiner)" />
          </div>
          <UAlert v-if="hubIsLocal" class="mt-2" color="warning" variant="subtle" icon="i-lucide-triangle-alert" :title="$t('install.localHub')" />
          <p class="mt-1 text-xs text-muted">
            {{ $t('install.oneLinerNote') }}
            <template v-if="dist.arches.length">{{ $t('install.readyBuilds', { arches: dist.arches.join(', ') }) }}</template>
            {{ dist.source ? $t('install.otherBuilt') : $t('install.otherUnsupported') }}
            {{ $t('install.tokenKept') }}
          </p>
        </li>
        <li>
          <p><span class="num mr-1.5 text-muted">2</span>{{ $t('install.whenRunning') }}</p>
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

      <UAlert v-if="error" color="error" variant="subtle" :title="error" icon="i-lucide-circle-alert" />
      <div class="flex gap-2">
        <UButton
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
