<script setup lang="ts">
/**
 * Guided "add a machine": the panel makes the machine's token, so the install command already
 * carries it and nothing has to be copied back from the Pi or NAS.
 */
const props = defineProps<{ initialName?: string; initialUrl?: string; installed?: boolean; cancelable?: boolean }>()
const emit = defineEmits<{ added: [name: string]; cancel: [] }>()

const toast = useToast()
const { refresh } = useNodes()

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
    toast.add({ title: 'Could not copy', description: 'Select the text and copy it by hand.', color: 'warning' })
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
    toast.add({ title: `${name} is connected`, color: 'success', icon: 'i-lucide-circle-check' })
    sessionStorage.removeItem(STORE)
    Object.assign(form, { name: '', url: '', token: newAgentToken() })
    existingToken.value = ''
    await refresh()
    emit('added', name)
  } catch (e) {
    const msg = apiError(e)
    error.value = /could not reach/i.test(msg)
      ? `${msg}. Is the install finished, and is port 8790 open on that machine?`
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
        { label: 'Install Nexus there', value: 'new' },
        { label: 'Already installed', value: 'existing' },
      ]"
      :content="false"
      size="sm"
      class="w-full"
    />

    <form class="mt-5 space-y-5" @submit.prevent="connect">
      <div class="grid gap-4 sm:grid-cols-2">
        <UFormField label="Name">
          <UInput v-model="form.name" placeholder="Raspberry Pi" class="w-full" />
        </UFormField>
        <UFormField label="Address" :hint="form.url.trim() ? normalizedUrl() : 'IP or host name'" :ui="{ hint: 'font-mono text-xs' }">
          <UInput v-model="form.url" placeholder="192.168.1.50" class="w-full font-mono" />
        </UFormField>
      </div>

      <ol v-if="mode === 'new'" class="space-y-4 text-sm">
        <li>
          <p><span class="num mr-1.5 text-muted">1</span>Copy Nexus onto the machine. On your PC, in the folder that holds Nexus:</p>
          <div class="mt-1.5 flex items-start gap-1 rounded-lg bg-elevated px-3 py-2">
            <pre class="min-w-0 flex-1 overflow-x-auto font-mono text-xs leading-5">{{ copyCmd }}</pre>
            <UButton size="xs" color="neutral" variant="ghost" :icon="copied === 'scp' ? 'i-lucide-check' : 'i-lucide-copy'" aria-label="Copy command" @click="copy('scp', copyCmd)" />
          </div>
          <p class="mt-1 text-xs text-muted">Replace USER with your login there, such as <code>pi</code>. Works in Windows PowerShell, macOS and Linux.</p>
        </li>
        <li>
          <p><span class="num mr-1.5 text-muted">2</span>On that machine, build and install. The token is already in the last line:</p>
          <div class="mt-1.5 flex items-start gap-1 rounded-lg bg-elevated px-3 py-2">
            <pre class="min-w-0 flex-1 overflow-x-auto font-mono text-xs leading-5">{{ installCmd }}</pre>
            <UButton size="xs" color="neutral" variant="ghost" :icon="copied === 'install' ? 'i-lucide-check' : 'i-lucide-copy'" aria-label="Copy install commands" @click="copy('install', installCmd)" />
          </div>
          <p class="mt-1 text-xs text-muted">
            For Debian-based systems: Raspberry Pi OS, Ubuntu, Debian, OpenMediaVault, TrueNAS SCALE. The first build takes 5 to 15 minutes on a Pi.
            Keep this page open or come back later: the token stays the same.
          </p>
        </li>
        <li>
          <p><span class="num mr-1.5 text-muted">3</span>When it says it's running, connect.</p>
        </li>
      </ol>

      <UFormField v-else label="Token" hint="Shown at the end of the install, or: sudo grep agent_token /etc/nexus/nexus.toml" :ui="{ hint: 'font-mono text-xs' }">
        <UInput v-model="existingToken" type="password" placeholder="64 characters" class="w-full font-mono" />
      </UFormField>

      <UAlert v-if="error" color="error" variant="subtle" :title="error" icon="i-lucide-circle-alert" />
      <div class="flex gap-2">
        <UButton
          type="submit"
          :loading="busy"
          :disabled="!form.name.trim() || !form.url.trim() || (mode === 'existing' && !existingToken.trim())"
          :label="busy ? 'Testing connection…' : 'Connect'"
        />
        <UButton v-if="cancelable" color="neutral" variant="ghost" label="Cancel" @click="emit('cancel')" />
      </div>
    </form>
  </div>
</template>
