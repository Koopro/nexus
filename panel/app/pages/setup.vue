<script setup lang="ts">
import type { NetworkMap } from '~/composables/network'

definePageMeta({ layout: false })

const { status, load, setGuideDone } = useSetup()
const { nodes, refresh: refreshNodes } = useNodes()
const toast = useToast()
const { t, locale } = useI18n()
const route = useRoute()
const { me } = useMe()

type Step = 'password' | 'view' | 'start' | 'intro' | 'machines' | 'network' | 'security'
// The password step stays in the list once done, so the progress reads true.
const hadPasswordStep = !!status.value?.needs_password
// "I just want it to work" skips the parts about agents, networks and nexus.toml.
const { simple, setSimple } = useSimple()
const steps = computed(() =>
  [
    hadPasswordStep && { id: 'password' as Step, label: t('setup.steps.password') },
    { id: 'view' as Step, label: t('setup.steps.view') },
    ...(simple.value
      ? [{ id: 'start' as Step, label: t('setup.start.title') }]
      : [
          { id: 'intro' as Step, label: t('setup.steps.intro') },
          { id: 'machines' as Step, label: t('setup.steps.machines') },
          { id: 'network' as Step, label: t('setup.steps.network') },
          { id: 'security' as Step, label: t('setup.steps.security') },
        ]),
  ].filter(Boolean) as { id: Step; label: string }[],
)
const initial = String(route.query.step ?? '')
const step = ref<Step>(
  status.value?.needs_password ? 'password' : (steps.value.find((s) => s.id === initial)?.id ?? 'view'),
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

const viewBusy = ref(false)
async function chooseView(on: boolean) {
  viewBusy.value = true
  try {
    await setSimple(on)
    step.value = on ? 'start' : 'intro'
  } catch (e) {
    toast.add({ title: t('setup.saveFailed'), description: apiError(e), color: 'error' })
  } finally {
    viewBusy.value = false
  }
}
// The name everyone can remember, if the hub has one; else the address that works right now.
const homeUrl = computed(() => (status.value?.local_name ? `http://${status.value.local_name}${location.port ? `:${location.port}` : ''}` : location.origin))

// Step 1: password
const pw = reactive({ code: '', username: 'admin', password: '', confirm: '' })
const pwBusy = ref(false)
const pwError = ref<string | null>(null)
// The installer's link carries the code behind the #, so nobody has to type it.
// Picked up by the auth middleware, which sees the link first.
const linkCode = useState<string>('setup-link-code', () => '')
const codeFromLink = ref(step.value === 'password' && !!linkCode.value)
if (codeFromLink.value) pw.code = linkCode.value
// Not left in the address bar, where it would end up in the history or a screenshot.
onMounted(() => location.hash && history.replaceState(history.state, '', location.pathname))
const MIN = 10
const pwProblem = computed(() => {
  if (!pw.password) return null
  if (pw.password.length < MIN) return t('setup.pw.tooShort', { min: MIN, n: pw.password.length })
  if (pw.confirm && pw.confirm !== pw.password) return t('setup.pw.differ')
  return null
})
const pwReady = computed(() => pw.code.trim() && pw.username.trim() && pw.password.length >= MIN && pw.password === pw.confirm)

async function setPassword() {
  pwBusy.value = true
  pwError.value = null
  try {
    await $fetch('/api/setup/password', { method: 'POST', body: { code: pw.code, username: pw.username.trim(), password: pw.password, language: locale.value }, credentials: 'same-origin' })
    useState('authed').value = true
    useMe().me.value = null
    await load()
    Object.assign(pw, { code: '', username: 'admin', password: '', confirm: '' })
    step.value = 'view'
  } catch (e) {
    pwError.value = apiError(e)
    // An old link: show the field, so a new code can go in.
    codeFromLink.value = false
    linkCode.value = ''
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
    toast.add({ title: t('setup.net.scanFailed'), description: apiError(e), color: 'error' })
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
      title: t('setup.sec.pwTitle'),
      text: t('setup.sec.pwHash'),
    },
    {
      ok: !!me.value?.two_factor,
      title: me.value?.two_factor ? t('setup.sec.tfaOnTitle') : t('setup.sec.tfaOffTitle'),
      text: me.value?.two_factor ? t('setup.sec.tfaOnText') : t('setup.sec.tfaOffText'),
    },
    {
      ok: null,
      title: t('setup.sec.lanTitle'),
      text: t('setup.sec.lanText'),
    },
    {
      ok: !!s?.secure_cookies,
      title: s?.secure_cookies ? t('setup.sec.httpsTitle') : t('setup.sec.httpTitle'),
      text: s?.secure_cookies
        ? t('setup.sec.httpsText')
        : t('setup.sec.httpText'),
    },
    {
      ok: !(f?.host_shell || f?.power),
      title: f?.host_shell || f?.power ? t('setup.sec.powerOnTitle') : t('setup.sec.powerOffTitle'),
      text:
        f?.host_shell || f?.power
          ? t('setup.sec.powerOnText')
          : t('setup.sec.powerOffText'),
    },
    {
      ok: true,
      title: t('setup.sec.tokenTitle'),
      text: t('setup.sec.tokenText'),
    },
  ]
})

const finishing = ref(false)
async function finish(to = '/') {
  finishing.value = true
  try {
    await setGuideDone(true)
    await navigateTo(to)
  } catch (e) {
    toast.add({ title: t('setup.saveFailed'), description: apiError(e), color: 'error' })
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
          <span class="text-[15px] font-semibold tracking-tight">{{ t('setup.title') }}</span>
        </div>
        <div class="flex items-center gap-1">
          <LanguageSwitch />
          <UButton v-if="step !== 'password'" color="neutral" variant="ghost" size="sm" :label="t('setup.skip')" @click="skip" />
        </div>
      </div>

      <!-- Progress -->
      <ol class="mt-8 flex items-center gap-2" :aria-label="t('setup.stepsAria')">
        <li v-for="(s, i) in steps" :key="s.id" class="flex flex-1 flex-col gap-1.5">
          <span class="h-1 rounded-full transition-colors" :class="i <= index ? 'bg-primary' : 'bg-accented'" />
          <span class="hidden text-xs sm:block" :class="i === index ? 'text-default font-medium' : 'text-muted'" :aria-current="i === index ? 'step' : undefined">
            {{ s.label }}
          </span>
        </li>
      </ol>

      <!-- 1. Password -->
      <section v-if="step === 'password'" class="mt-10">
        <h1 class="text-2xl font-semibold tracking-tight">{{ t('setup.pw.welcome') }}</h1>
        <p class="mt-1 text-muted">{{ t('setup.pw.intro') }}</p>
        <form class="mt-8 space-y-4" @submit.prevent="setPassword">
          <p v-if="codeFromLink" class="flex items-center gap-2 text-sm text-muted">
            <UIcon name="i-lucide-circle-check" class="size-4 text-primary" />{{ t('setup.pw.codeFromLink') }}
          </p>
          <UFormField v-else :label="t('setup.pw.code')" :ui="{ hint: 'text-xs' }">
            <UInput v-model="pw.code" placeholder="XXXX-XXXX-XXXX-XXXX" autocomplete="off" spellcheck="false" autofocus size="lg" class="w-full font-mono uppercase" />
            <template #help>
              <i18n-t keypath="setup.pw.codeHelp" tag="span" class="text-xs">
                <template #cat><code class="rounded bg-elevated px-1">sudo cat /var/lib/nexus/setup-code</code></template>
                <template #journal><code class="rounded bg-elevated px-1">journalctl -u nexus | grep "setup code"</code></template>
                <template #docker><code class="rounded bg-elevated px-1">docker compose logs nexus</code></template>
              </i18n-t>
            </template>
          </UFormField>
          <UFormField :label="t('setup.pw.username')" :hint="t('setup.pw.usernameHint')" :ui="{ hint: 'text-xs' }">
            <UInput v-model="pw.username" autocomplete="username" autocapitalize="none" spellcheck="false" size="lg" class="w-full" />
          </UFormField>
          <UFormField :label="t('setup.pw.password')" :error="pwProblem && pw.password.length < MIN ? pwProblem : undefined">
            <UInput v-model="pw.password" type="password" autocomplete="new-password" size="lg" class="w-full" />
          </UFormField>
          <UFormField :label="t('setup.pw.repeat')" :error="pwProblem && pw.password.length >= MIN ? pwProblem : undefined">
            <UInput v-model="pw.confirm" type="password" autocomplete="new-password" size="lg" class="w-full" />
          </UFormField>
          <UAlert v-if="pwError" color="error" variant="subtle" :title="pwError" icon="i-lucide-circle-alert" />
          <UButton type="submit" block size="lg" :loading="pwBusy" :disabled="!pwReady" :label="pwBusy ? t('common.saving') : t('setup.pw.submit')" />
        </form>
      </section>

      <!-- 2. Simple or everything -->
      <section v-else-if="step === 'view'" class="mt-10">
        <h1 class="text-2xl font-semibold tracking-tight">{{ t('setup.view.title') }}</h1>
        <p class="mt-1 text-muted">{{ t('setup.view.text') }}</p>
        <div class="mt-8 grid gap-3 sm:grid-cols-2">
          <button
            v-for="v in [{ on: true, id: 'simple', icon: 'i-lucide-sprout' }, { on: false, id: 'full', icon: 'i-lucide-layout-list' }]"
            :key="v.id"
            type="button"
            :disabled="viewBusy"
            class="flex flex-col items-start rounded-xl border border-default p-5 text-left transition-colors hover:border-accented hover:bg-elevated/50"
            @click="chooseView(v.on)"
          >
            <UIcon :name="v.icon" class="size-5 text-primary" />
            <span class="mt-3 block font-medium">{{ t(`setup.view.${v.id}`) }}</span>
            <span class="mt-1 block text-sm text-muted">{{ t(`setup.view.${v.id}Text`) }}</span>
            <span v-if="v.on" class="mt-3 block text-xs text-primary">{{ t('setup.view.recommended') }}</span>
          </button>
        </div>
      </section>

      <!-- 3. Simple: three facts, then the apps -->
      <section v-else-if="step === 'start'" class="mt-10">
        <h1 class="text-2xl font-semibold tracking-tight">{{ t('setup.start.title') }}</h1>
        <p class="mt-1 text-muted">{{ t('setup.start.text') }}</p>
        <ul class="mt-6 space-y-3">
          <li v-for="x in [{ id: 'address', icon: 'i-lucide-house' }, { id: 'safe', icon: 'i-lucide-shield-check' }, { id: 'backup', icon: 'i-lucide-archive' }]" :key="x.id" class="flex gap-3 rounded-xl border border-default p-4">
            <UIcon :name="x.icon" class="mt-0.5 size-5 shrink-0 text-primary" />
            <div class="min-w-0">
              <p class="font-medium">{{ t(`setup.start.${x.id}`) }}</p>
              <i18n-t :keypath="`setup.start.${x.id}Text`" tag="p" class="mt-0.5 text-sm text-muted">
                <template #url><span class="select-all break-all font-medium text-default">{{ homeUrl }}</span></template>
              </i18n-t>
            </div>
          </li>
        </ul>
        <div class="mt-8 flex justify-between">
          <UButton color="neutral" variant="ghost" icon="i-lucide-arrow-left" :label="t('common.back')" @click="go(-1)" />
          <UButton trailing-icon="i-lucide-arrow-right" :label="t('setup.start.go')" :loading="finishing" @click="finish('/apps')" />
        </div>
      </section>

      <!-- 2. How it works -->
      <section v-else-if="step === 'intro'" class="mt-10">
        <h1 class="text-2xl font-semibold tracking-tight">{{ t('setup.intro.title') }}</h1>
        <p class="mt-1 text-muted">{{ t('setup.intro.text') }}</p>
        <div class="mt-8 grid gap-3 sm:grid-cols-2">
          <div class="rounded-xl border border-default p-5">
            <UIcon name="i-lucide-layout-dashboard" class="size-5 text-primary" />
            <p class="mt-3 font-medium">{{ t('setup.intro.hubTitle') }}</p>
            <p class="mt-1 text-sm text-muted">
              {{ t('setup.intro.hubText') }}
            </p>
          </div>
          <div class="rounded-xl border border-default p-5">
            <UIcon name="i-lucide-server" class="size-5 text-primary" />
            <p class="mt-3 font-medium">{{ t('setup.intro.agentTitle') }}</p>
            <p class="mt-1 text-sm text-muted">
              {{ t('setup.intro.agentText') }}
            </p>
          </div>
        </div>
        <p class="mt-4 text-sm text-muted">
          {{ t('setup.intro.pc') }}
        </p>
        <div class="mt-8 flex justify-end">
          <UButton trailing-icon="i-lucide-arrow-right" :label="t('setup.intro.next')" @click="go(1)" />
        </div>
      </section>

      <!-- 3. Machines -->
      <section v-else-if="step === 'machines'" class="mt-10">
        <h1 class="text-2xl font-semibold tracking-tight">{{ t('setup.machines.title') }}</h1>
        <p class="mt-1 text-muted">{{ t('setup.machines.text') }}</p>

        <ul class="mt-6 divide-y divide-default rounded-xl border border-default">
          <li v-for="n in nodes" :key="n.id" class="flex items-center gap-3 px-4 py-3">
            <UIcon name="i-lucide-circle-check" class="size-4 text-primary" />
            <span class="flex-1 font-medium">{{ n.name }}</span>
            <span class="font-mono text-xs text-muted">{{ n.local ? t('setup.machines.thisHub') : n.url }}</span>
          </li>
        </ul>

        <div class="mt-6 rounded-xl border border-default p-6">
          <h2 class="font-semibold">{{ nodes.length > 1 ? t('setup.machines.another') : t('setup.machines.first') }}</h2>
          <AddMachine class="mt-4" />
        </div>

        <div class="mt-8 flex justify-between">
          <UButton color="neutral" variant="ghost" icon="i-lucide-arrow-left" :label="t('common.back')" @click="go(-1)" />
          <UButton
            trailing-icon="i-lucide-arrow-right"
            :label="nodes.length > 1 ? t('setup.continue') : t('setup.later')"
            :color="nodes.length > 1 ? 'primary' : 'neutral'"
            :variant="nodes.length > 1 ? 'solid' : 'ghost'"
            @click="go(1)"
          />
        </div>
      </section>

      <!-- 4. Network -->
      <section v-else-if="step === 'network'" class="mt-10">
        <h1 class="text-2xl font-semibold tracking-tight">{{ t('setup.net.title') }}</h1>
        <p class="mt-1 text-muted">
          {{ t('setup.net.text') }}
        </p>

        <div class="mt-6 rounded-xl border border-default p-6">
          <template v-if="status?.discovery === false || map?.enabled === false">
            <p class="font-medium">{{ t('setup.net.off') }}</p>
            <i18n-t keypath="setup.net.offHow" tag="p" class="mt-1 text-sm text-muted"><template #setting><code class="rounded bg-elevated px-1">[discovery] enabled = true</code></template></i18n-t>
          </template>
          <template v-else-if="map?.scanning">
            <div class="flex items-center gap-3">
              <UIcon name="i-lucide-loader-circle" class="size-5 animate-spin text-primary" />
              <p class="font-medium">{{ t('setup.net.scanning', { what: map.subnets.map((s) => s.cidr).join(', ') || t('setup.net.yourNetwork') }) }}</p>
            </div>
            <p class="mt-1 text-sm text-muted">{{ t('setup.net.takes') }}</p>
          </template>
          <template v-else-if="map?.last_scan">
            <p class="font-medium">{{ t('setup.net.found', map.devices.length) }}</p>
            <p v-if="nexusFound.length" class="mt-1 text-sm text-muted">
              {{ t('setup.net.nexusFound', { n: nexusFound.length, list: nexusFound.map((d) => d.name ?? d.hostname ?? d.ip).join(', ') }) }}
            </p>
            <div class="mt-4 flex gap-2">
              <UButton to="/network" icon="i-lucide-network" :label="t('setup.net.openMap')" color="neutral" variant="outline" />
              <UButton icon="i-lucide-refresh-cw" :label="t('setup.net.again')" color="neutral" variant="ghost" :loading="scanBusy" @click="scan" />
            </div>
          </template>
          <template v-else>
            <p class="font-medium">{{ t('setup.net.none') }}</p>
            <p class="mt-1 text-sm text-muted">{{ t('setup.net.interval') }}</p>
            <UButton class="mt-4" icon="i-lucide-radar" :label="t('setup.net.now')" :loading="scanBusy" @click="scan" />
          </template>
        </div>

        <div class="mt-8 flex justify-between">
          <UButton color="neutral" variant="ghost" icon="i-lucide-arrow-left" :label="t('common.back')" @click="go(-1)" />
          <UButton trailing-icon="i-lucide-arrow-right" :label="t('setup.continue')" @click="go(1)" />
        </div>
      </section>

      <!-- 5. Security -->
      <section v-else-if="step === 'security'" class="mt-10">
        <h1 class="text-2xl font-semibold tracking-tight">{{ t('setup.sec.title') }}</h1>
        <p class="mt-1 text-muted">{{ t('setup.sec.text') }}</p>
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
          <UButton color="neutral" variant="ghost" icon="i-lucide-arrow-left" :label="t('common.back')" @click="go(-1)" />
          <UButton icon="i-lucide-check" :label="t('setup.finish')" :loading="finishing" @click="finish()" />
        </div>
      </section>
    </div>
  </div>
</template>
