<script setup lang="ts">
import type { NetworkMap } from '~/composables/network'

definePageMeta({ layout: false })

const { status, load, setGuideDone } = useSetup()
const { nodes, refresh: refreshNodes } = useNodes()
const toast = useToast()
const route = useRoute()

type Step = 'password' | 'intro' | 'machines' | 'network' | 'security'
// The password step stays in the list once done, so the progress reads true.
const hadPasswordStep = !!status.value?.needs_password
const steps = computed(() =>
  [
    hadPasswordStep && { id: 'password' as Step, label: 'Password' },
    { id: 'intro' as Step, label: 'How it works' },
    { id: 'machines' as Step, label: 'Machines' },
    { id: 'network' as Step, label: 'Network' },
    { id: 'security' as Step, label: 'Security' },
  ].filter(Boolean) as { id: Step; label: string }[],
)
const initial = String(route.query.step ?? '')
const step = ref<Step>(
  status.value?.needs_password ? 'password' : (steps.value.find((s) => s.id === initial)?.id ?? 'intro'),
)
const index = computed(() => steps.value.findIndex((s) => s.id === step.value))
function go(delta: number) {
  const next = steps.value[index.value + delta]
  if (next) step.value = next.id
}

watch(
  step,
  (s) => {
    if (s !== 'password') refreshNodes().catch(() => {})
    if (s === 'network') loadMap()
  },
  { immediate: true },
)

// Step 1: password
const pw = reactive({ code: '', password: '', confirm: '' })
const pwBusy = ref(false)
const pwError = ref<string | null>(null)
const MIN = 10
const pwProblem = computed(() => {
  if (!pw.password) return null
  if (pw.password.length < MIN) return `At least ${MIN} characters (${pw.password.length} so far)`
  if (pw.confirm && pw.confirm !== pw.password) return 'The two passwords differ'
  return null
})
const pwReady = computed(() => pw.code.trim() && pw.password.length >= MIN && pw.password === pw.confirm)

async function setPassword() {
  pwBusy.value = true
  pwError.value = null
  try {
    await $fetch('/api/setup/password', { method: 'POST', body: { code: pw.code, password: pw.password }, credentials: 'same-origin' })
    useState('authed').value = true
    await load()
    Object.assign(pw, { code: '', password: '', confirm: '' })
    step.value = 'intro'
  } catch (e) {
    pwError.value = apiError(e)
  } finally {
    pwBusy.value = false
  }
}

// Step 4: network
const map = ref<NetworkMap | null>(null)
const scanBusy = ref(false)
let mapTimer: ReturnType<typeof setTimeout> | undefined
async function loadMap() {
  clearTimeout(mapTimer)
  try {
    map.value = await api<NetworkMap>(nodePath('local', 'network'))
  } catch {
    map.value = null
  }
  if (map.value?.scanning && step.value === 'network') mapTimer = setTimeout(loadMap, 2000)
}
onBeforeUnmount(() => clearTimeout(mapTimer))
async function scan() {
  scanBusy.value = true
  try {
    await api(nodePath('local', 'network/scan'), { method: 'POST' })
    await loadMap()
  } catch (e) {
    toast.add({ title: 'Could not start a scan', description: apiError(e), color: 'error' })
  } finally {
    scanBusy.value = false
  }
}
const nexusFound = computed(() => map.value?.devices.filter((d) => d.nexus && !d.is_self) ?? [])

// Step 5: security
const checks = computed(() => {
  const s = status.value
  const f = s?.features
  return [
    {
      ok: true,
      title: 'The panel has a password',
      text: s?.password_in_config
        ? 'Set in nexus.toml. Wrong guesses are slowed down.'
        : 'Stored as an Argon2 hash on the hub. Wrong guesses are slowed down.',
    },
    {
      ok: null,
      title: 'Keep Nexus inside your network',
      text: "Don't forward port 8790 on your router. To reach Nexus from outside, use a VPN such as WireGuard or Tailscale.",
    },
    {
      ok: !!s?.secure_cookies,
      title: s?.secure_cookies ? 'Cookies are HTTPS-only' : 'Plain HTTP on your LAN',
      text: s?.secure_cookies
        ? 'panel.secure_cookies is on.'
        : 'Fine at home. If you put Nexus behind an HTTPS reverse proxy (Caddy, Traefik), set panel.secure_cookies = true in nexus.toml.',
    },
    {
      ok: !(f?.host_shell || f?.power),
      title: f?.host_shell || f?.power ? 'Powerful features are on' : 'Host shell and power are off',
      text:
        f?.host_shell || f?.power
          ? 'Host shell or reboot is enabled on this hub. Turn them on only where you need them, in [features] of nexus.toml.'
          : 'Opening a shell on a machine or rebooting it stays off until you turn it on in nexus.toml, per machine.',
    },
    {
      ok: true,
      title: 'Each machine has its own token',
      text: 'The hub keeps them in /var/lib/nexus/nodes.json, readable by root only. Disconnecting a machine in the panel removes its token there.',
    },
  ]
})

const finishing = ref(false)
async function finish() {
  finishing.value = true
  try {
    await setGuideDone(true)
    await navigateTo('/')
  } catch (e) {
    toast.add({ title: 'Could not save', description: apiError(e), color: 'error' })
  } finally {
    finishing.value = false
  }
}
async function skip() {
  await setGuideDone(true).catch(() => {})
  await navigateTo('/')
}
</script>

<template>
  <div class="flex min-h-dvh justify-center p-4 sm:items-center">
    <div class="w-full max-w-2xl py-8">
      <div class="flex items-center justify-between">
        <div class="flex items-center gap-2.5">
          <img src="/favicon.svg" alt="" class="size-7" />
          <span class="text-[15px] font-semibold tracking-tight">Nexus setup</span>
        </div>
        <UButton v-if="step !== 'password'" color="neutral" variant="ghost" size="sm" label="Skip for now" @click="skip" />
      </div>

      <!-- Progress -->
      <ol class="mt-8 flex items-center gap-2" aria-label="Setup steps">
        <li v-for="(s, i) in steps" :key="s.id" class="flex flex-1 flex-col gap-1.5">
          <span class="h-1 rounded-full transition-colors" :class="i <= index ? 'bg-primary' : 'bg-accented'" />
          <span class="hidden text-xs sm:block" :class="i === index ? 'text-default font-medium' : 'text-muted'" :aria-current="i === index ? 'step' : undefined">
            {{ s.label }}
          </span>
        </li>
      </ol>

      <!-- 1. Password -->
      <section v-if="step === 'password'" class="mt-10">
        <h1 class="text-2xl font-semibold tracking-tight">Welcome to Nexus</h1>
        <p class="mt-1 text-muted">Choose the password for this panel. Only someone with access to this server can do this.</p>
        <form class="mt-8 space-y-4" @submit.prevent="setPassword">
          <UFormField label="Setup code" :ui="{ hint: 'text-xs' }">
            <UInput v-model="pw.code" placeholder="XXXX-XXXX-XXXX-XXXX" autocomplete="off" spellcheck="false" autofocus size="lg" class="w-full font-mono uppercase" />
            <template #help>
              <span class="text-xs">
                Printed at the end of the install. On the server, show it again with
                <code class="rounded bg-elevated px-1">sudo cat /var/lib/nexus/setup-code</code>
                or <code class="rounded bg-elevated px-1">journalctl -u nexus | grep "setup code"</code>
                (Docker: <code class="rounded bg-elevated px-1">docker compose logs nexus</code>).
              </span>
            </template>
          </UFormField>
          <UFormField label="Password" :error="pwProblem && pw.password.length < MIN ? pwProblem : undefined">
            <UInput v-model="pw.password" type="password" autocomplete="new-password" size="lg" class="w-full" />
          </UFormField>
          <UFormField label="Repeat password" :error="pwProblem && pw.password.length >= MIN ? pwProblem : undefined">
            <UInput v-model="pw.confirm" type="password" autocomplete="new-password" size="lg" class="w-full" />
          </UFormField>
          <UAlert v-if="pwError" color="error" variant="subtle" :title="pwError" icon="i-lucide-circle-alert" />
          <UButton type="submit" block size="lg" :loading="pwBusy" :disabled="!pwReady" :label="pwBusy ? 'Saving…' : 'Set password and continue'" />
        </form>
      </section>

      <!-- 2. How it works -->
      <section v-else-if="step === 'intro'" class="mt-10">
        <h1 class="text-2xl font-semibold tracking-tight">Where Nexus runs</h1>
        <p class="mt-1 text-muted">One Nexus program, installed on every machine you want to see. One of them also shows this panel.</p>
        <div class="mt-8 grid gap-3 sm:grid-cols-2">
          <div class="rounded-xl border border-default p-5">
            <UIcon name="i-lucide-layout-dashboard" class="size-5 text-primary" />
            <p class="mt-3 font-medium">The hub: this machine</p>
            <p class="mt-1 text-sm text-muted">
              Serves the panel and talks to the other machines. Put it on something that is always on, like a home server, your NAS or a Pi.
            </p>
          </div>
          <div class="rounded-xl border border-default p-5">
            <UIcon name="i-lucide-server" class="size-5 text-primary" />
            <p class="mt-3 font-medium">Agents: every other machine</p>
            <p class="mt-1 text-sm text-muted">
              Raspberry Pi, NAS, media server. Each runs Nexus without the panel and only answers the hub, with its own secret token.
            </p>
          </div>
        </div>
        <p class="mt-4 text-sm text-muted">
          Your Windows PC doesn't need Nexus: you just open this panel in the browser. The next step gives you the commands for each machine.
        </p>
        <div class="mt-8 flex justify-end">
          <UButton trailing-icon="i-lucide-arrow-right" label="Add machines" @click="go(1)" />
        </div>
      </section>

      <!-- 3. Machines -->
      <section v-else-if="step === 'machines'" class="mt-10">
        <h1 class="text-2xl font-semibold tracking-tight">Add your machines</h1>
        <p class="mt-1 text-muted">Connect each Pi, NAS or server. You can add more later under Manage machines.</p>

        <ul class="mt-6 divide-y divide-default rounded-xl border border-default">
          <li v-for="n in nodes" :key="n.id" class="flex items-center gap-3 px-4 py-3">
            <UIcon name="i-lucide-circle-check" class="size-4 text-primary" />
            <span class="flex-1 font-medium">{{ n.name }}</span>
            <span class="font-mono text-xs text-muted">{{ n.local ? 'this hub' : n.url }}</span>
          </li>
        </ul>

        <div class="mt-6 rounded-xl border border-default p-6">
          <h2 class="font-semibold">{{ nodes.length > 1 ? 'Add another machine' : 'Add your first machine' }}</h2>
          <AddMachine class="mt-4" />
        </div>

        <div class="mt-8 flex justify-between">
          <UButton color="neutral" variant="ghost" icon="i-lucide-arrow-left" label="Back" @click="go(-1)" />
          <UButton
            trailing-icon="i-lucide-arrow-right"
            :label="nodes.length > 1 ? 'Continue' : 'Do this later'"
            :color="nodes.length > 1 ? 'primary' : 'neutral'"
            :variant="nodes.length > 1 ? 'solid' : 'ghost'"
            @click="go(1)"
          />
        </div>
      </section>

      <!-- 4. Network -->
      <section v-else-if="step === 'network'" class="mt-10">
        <h1 class="text-2xl font-semibold tracking-tight">See your network</h1>
        <p class="mt-1 text-muted">
          Nexus can find the devices on your LAN (router, switches, NAS, TVs, printers) and draw them as a map. It only looks: no root, nothing installed on them.
        </p>

        <div class="mt-6 rounded-xl border border-default p-6">
          <template v-if="status?.discovery === false || map?.enabled === false">
            <p class="font-medium">Network discovery is off on this hub</p>
            <p class="mt-1 text-sm text-muted">Turn it on with <code class="rounded bg-elevated px-1">[discovery] enabled = true</code> in nexus.toml and restart Nexus.</p>
          </template>
          <template v-else-if="map?.scanning">
            <div class="flex items-center gap-3">
              <UIcon name="i-lucide-loader-circle" class="size-5 animate-spin text-primary" />
              <p class="font-medium">Scanning {{ map.subnets.map((s) => s.cidr).join(', ') || 'your network' }}…</p>
            </div>
            <p class="mt-1 text-sm text-muted">Takes up to a minute. You can go on, it continues in the background.</p>
          </template>
          <template v-else-if="map?.last_scan">
            <p class="font-medium"><span class="num">{{ map.devices.length }}</span> devices found</p>
            <p v-if="nexusFound.length" class="mt-1 text-sm text-muted">
              {{ nexusFound.length }} of them already run Nexus: {{ nexusFound.map((d) => d.name ?? d.hostname ?? d.ip).join(', ') }}. You can connect them from the map.
            </p>
            <div class="mt-4 flex gap-2">
              <UButton to="/network" icon="i-lucide-network" label="Open the map" color="neutral" variant="outline" />
              <UButton icon="i-lucide-refresh-cw" label="Scan again" color="neutral" variant="ghost" :loading="scanBusy" @click="scan" />
            </div>
          </template>
          <template v-else>
            <p class="font-medium">No scan yet</p>
            <p class="mt-1 text-sm text-muted">After this, Nexus rescans every 15 minutes. Change that in [discovery] of nexus.toml.</p>
            <UButton class="mt-4" icon="i-lucide-radar" label="Scan now" :loading="scanBusy" @click="scan" />
          </template>
        </div>

        <div class="mt-8 flex justify-between">
          <UButton color="neutral" variant="ghost" icon="i-lucide-arrow-left" label="Back" @click="go(-1)" />
          <UButton trailing-icon="i-lucide-arrow-right" label="Continue" @click="go(1)" />
        </div>
      </section>

      <!-- 5. Security -->
      <section v-else-if="step === 'security'" class="mt-10">
        <h1 class="text-2xl font-semibold tracking-tight">How your setup is protected</h1>
        <p class="mt-1 text-muted">Nexus can control your machines, so it is locked down by default. Here is where you stand.</p>
        <ul class="mt-6 space-y-3">
          <li v-for="c in checks" :key="c.title" class="flex gap-3 rounded-xl border border-default p-4">
            <UIcon
              :name="c.ok === true ? 'i-lucide-shield-check' : c.ok === false ? 'i-lucide-shield-alert' : 'i-lucide-info'"
              class="mt-0.5 size-5 shrink-0"
              :class="c.ok === true ? 'text-primary' : c.ok === false ? 'text-warning' : 'text-muted'"
            />
            <div>
              <p class="font-medium">{{ c.title }}</p>
              <p class="mt-0.5 text-sm text-muted">{{ c.text }}</p>
            </div>
          </li>
        </ul>
        <div class="mt-8 flex justify-between">
          <UButton color="neutral" variant="ghost" icon="i-lucide-arrow-left" label="Back" @click="go(-1)" />
          <UButton icon="i-lucide-check" label="Finish setup" :loading="finishing" @click="finish" />
        </div>
      </section>
    </div>
  </div>
</template>
