<script setup lang="ts">
import type { SessionInfo, User } from '~/composables/useAccount'

const { t } = useI18n()
const toast = useToast()
const { me } = useMe()

const sessions = ref<SessionInfo[]>([])
async function load() {
  const res = await api<{ user: User; sessions: SessionInfo[] }>('/api/account')
  me.value = res.user
  sessions.value = res.sessions
}
onMounted(() => load().catch((e) => toast.add({ title: t('common.requestFailed'), description: apiError(e), color: 'error' })))

// Password
const pw = reactive({ current: '', next: '', confirm: '' })
const pwBusy = ref(false)
const MIN = 10
const pwProblem = computed(() => {
  if (pw.next && pw.next.length < MIN) return t('setup.pw.tooShort', { min: MIN, n: pw.next.length })
  if (pw.confirm && pw.confirm !== pw.next) return t('setup.pw.differ')
  return null
})
const pwReady = computed(() => pw.current && pw.next.length >= MIN && pw.next === pw.confirm)
async function changePassword() {
  pwBusy.value = true
  try {
    await api('/api/account/password', { method: 'POST', body: { current: pw.current, new: pw.next } })
    Object.assign(pw, { current: '', next: '', confirm: '' })
    toast.add({ title: t('account.password.changed'), color: 'success' })
    await load()
  } catch (e) {
    toast.add({ title: t('account.password.failed'), description: apiError(e), color: 'error' })
  } finally {
    pwBusy.value = false
  }
}

// Two-factor sign-in. Steps: confirm password -> scan -> enter first code -> save recovery codes.
type TfaStep = 'idle' | 'password' | 'scan' | 'codes'
const tfa = ref<TfaStep>('idle')
const tfaAction = ref<'enable' | 'disable' | 'recovery'>('enable')
const tfaPassword = ref('')
const tfaCode = ref('')
const tfaBusy = ref(false)
const tfaError = ref<string | null>(null)
const enroll = ref<{ secret: string; uri: string; qr: string } | null>(null)
const recoveryCodes = ref<string[]>([])

function startTfa(action: 'enable' | 'disable' | 'recovery') {
  tfaAction.value = action
  tfaPassword.value = ''
  tfaCode.value = ''
  tfaError.value = null
  tfa.value = 'password'
}

async function confirmPassword() {
  tfaBusy.value = true
  tfaError.value = null
  try {
    const body = { password: tfaPassword.value }
    if (tfaAction.value === 'enable') {
      enroll.value = await api('/api/account/2fa/setup', { method: 'POST', body })
      tfa.value = 'scan'
    } else if (tfaAction.value === 'disable') {
      await api('/api/account/2fa/disable', { method: 'POST', body })
      tfa.value = 'idle'
      toast.add({ title: t('account.tfa.disabled'), color: 'success' })
      await load()
    } else {
      const res = await api<{ recovery_codes: string[] }>('/api/account/2fa/recovery', { method: 'POST', body })
      recoveryCodes.value = res.recovery_codes
      tfa.value = 'codes'
      await load()
    }
  } catch (e) {
    tfaError.value = apiError(e)
  } finally {
    tfaPassword.value = ''
    tfaBusy.value = false
  }
}

async function enable() {
  tfaBusy.value = true
  tfaError.value = null
  try {
    const res = await api<{ recovery_codes: string[] }>('/api/account/2fa/enable', { method: 'POST', body: { code: tfaCode.value } })
    recoveryCodes.value = res.recovery_codes
    enroll.value = null
    tfa.value = 'codes'
    await load()
  } catch (e) {
    tfaError.value = apiError(e)
    tfaCode.value = ''
  } finally {
    tfaBusy.value = false
  }
}

const copied = ref(false)
async function copyCodes() {
  await copyText(recoveryCodes.value.join('\n'))
  copied.value = true
  setTimeout(() => (copied.value = false), 2000)
}
function downloadCodes() {
  const blob = new Blob([`Nexus recovery codes (${me.value?.username})\n\n${recoveryCodes.value.join('\n')}\n`], { type: 'text/plain' })
  const a = document.createElement('a')
  a.href = URL.createObjectURL(blob)
  a.download = 'nexus-recovery-codes.txt'
  a.click()
  URL.revokeObjectURL(a.href)
}
function finishCodes() {
  recoveryCodes.value = []
  tfa.value = 'idle'
}
const secretGroups = computed(() => enroll.value?.secret.match(/.{1,4}/g)?.join(' ') ?? '')

// Sessions
async function revoke(s: SessionInfo) {
  try {
    await api(`/api/account/sessions/${encodeURIComponent(s.id)}`, { method: 'DELETE' })
    await load()
  } catch (e) {
    toast.add({ title: t('common.requestFailed'), description: apiError(e), color: 'error' })
  }
}
async function revokeOthers() {
  try {
    await api('/api/account/sessions/revoke-others', { method: 'POST' })
    await load()
    toast.add({ title: t('account.sessions.othersEnded'), color: 'success' })
  } catch (e) {
    toast.add({ title: t('common.requestFailed'), description: apiError(e), color: 'error' })
  }
}
</script>

<template>
  <UDashboardPanel id="account">
    <template #header>
      <UDashboardNavbar :title="t('account.title')">
        <template #leading><UDashboardSidebarCollapse /></template>
      </UDashboardNavbar>
    </template>
    <template #body>
      <div class="mx-auto w-full max-w-2xl space-y-10 py-2">
        <section v-if="me">
          <h2 class="text-2xl font-semibold tracking-tight">{{ me.username }}</h2>
          <p class="mt-1 text-muted">
            {{ t('account.signedInAs', { role: t(`account.roles.${me.role}`) }) }}
            <span class="text-dimmed">· {{ t(`account.roleText.${me.role}`) }}</span>
          </p>
        </section>

        <!-- Two-factor -->
        <section>
          <div class="flex items-start justify-between gap-4">
            <div>
              <h2 class="text-lg font-semibold">{{ t('account.tfa.title') }}</h2>
              <p class="mt-1 text-sm text-muted">{{ t('account.tfa.intro') }}</p>
            </div>
            <UBadge v-if="me" :color="me.two_factor ? 'success' : 'neutral'" variant="subtle" :label="me.two_factor ? t('account.tfa.on') : t('account.tfa.off')" />
          </div>

          <div class="mt-4 rounded-xl border border-default p-4">
            <!-- idle -->
            <div v-if="tfa === 'idle'" class="flex flex-wrap items-center gap-2">
              <template v-if="me?.two_factor">
                <p class="mr-auto text-sm text-muted">{{ t('account.tfa.recoveryLeft', { n: me.recovery_left }, me.recovery_left) }}</p>
                <UButton color="neutral" variant="outline" icon="i-lucide-key-round" :label="t('account.tfa.newCodes')" @click="startTfa('recovery')" />
                <UButton color="error" variant="ghost" :label="t('account.tfa.turnOff')" @click="startTfa('disable')" />
              </template>
              <template v-else>
                <p class="mr-auto text-sm text-muted">{{ t('account.tfa.offText') }}</p>
                <UButton icon="i-lucide-shield-check" :label="t('account.tfa.turnOn')" @click="startTfa('enable')" />
              </template>
            </div>

            <!-- password -->
            <form v-else-if="tfa === 'password'" class="space-y-3" @submit.prevent="confirmPassword">
              <UFormField :label="t('account.tfa.confirmPassword')">
                <UInput v-model="tfaPassword" type="password" autocomplete="current-password" autofocus class="w-full" />
              </UFormField>
              <UAlert v-if="tfaError" color="error" variant="subtle" :title="tfaError" icon="i-lucide-circle-alert" />
              <div class="flex justify-end gap-2">
                <UButton color="neutral" variant="ghost" :label="t('common.cancel')" @click="tfa = 'idle'" />
                <UButton
                  type="submit"
                  :color="tfaAction === 'disable' ? 'error' : 'primary'"
                  :loading="tfaBusy"
                  :disabled="!tfaPassword"
                  :label="tfaAction === 'disable' ? t('account.tfa.turnOff') : t('account.continue')"
                />
              </div>
            </form>

            <!-- scan -->
            <form v-else-if="tfa === 'scan' && enroll" class="space-y-4" @submit.prevent="enable">
              <ol class="list-decimal space-y-1 pl-5 text-sm text-muted">
                <li>{{ t('account.tfa.step1') }}</li>
                <li>{{ t('account.tfa.step2') }}</li>
              </ol>
              <div class="flex flex-col items-center gap-3 sm:flex-row sm:items-start">
                <!-- eslint-disable-next-line vue/no-v-html -- SVG made by the hub from the otpauth URI -->
                <div class="size-48 shrink-0 overflow-hidden rounded-lg bg-white p-1 [&>svg]:size-full" v-html="enroll.qr" />
                <div class="min-w-0 space-y-2 text-sm">
                  <p class="text-muted">{{ t('account.tfa.manual') }}</p>
                  <p class="font-mono text-base break-all select-all">{{ secretGroups }}</p>
                  <p class="text-xs text-dimmed">{{ t('account.tfa.manualHint') }}</p>
                </div>
              </div>
              <UFormField :label="t('account.tfa.firstCode')">
                <UInput v-model="tfaCode" inputmode="numeric" autocomplete="one-time-code" placeholder="123456" autofocus class="w-40 font-mono tracking-widest" />
              </UFormField>
              <UAlert v-if="tfaError" color="error" variant="subtle" :title="tfaError" icon="i-lucide-circle-alert" />
              <div class="flex justify-end gap-2">
                <UButton color="neutral" variant="ghost" :label="t('common.cancel')" @click="tfa = 'idle'; enroll = null" />
                <UButton type="submit" :loading="tfaBusy" :disabled="!/^\d{6}$/.test(tfaCode.trim())" :label="t('account.tfa.activate')" />
              </div>
            </form>

            <!-- recovery codes -->
            <div v-else-if="tfa === 'codes'" class="space-y-4">
              <UAlert color="warning" variant="subtle" icon="i-lucide-triangle-alert" :title="t('account.tfa.codesTitle')" :description="t('account.tfa.codesText')" />
              <ul class="grid grid-cols-2 gap-x-6 gap-y-1 rounded-lg bg-elevated p-4 font-mono text-sm sm:grid-cols-2">
                <li v-for="c in recoveryCodes" :key="c" class="select-all">{{ c }}</li>
              </ul>
              <div class="flex flex-wrap justify-end gap-2">
                <UButton color="neutral" variant="outline" :icon="copied ? 'i-lucide-check' : 'i-lucide-copy'" :label="t('account.tfa.copy')" @click="copyCodes" />
                <UButton color="neutral" variant="outline" icon="i-lucide-download" :label="t('account.tfa.download')" @click="downloadCodes" />
                <UButton :label="t('account.tfa.saved')" @click="finishCodes" />
              </div>
            </div>
          </div>
        </section>

        <LazyPushDevices />

        <!-- Password -->
        <section>
          <h2 class="text-lg font-semibold">{{ t('account.password.title') }}</h2>
          <p class="mt-1 text-sm text-muted">{{ t('account.password.intro') }}</p>
          <form class="mt-4 space-y-3 rounded-xl border border-default p-4" @submit.prevent="changePassword">
            <UFormField :label="t('account.password.current')">
              <UInput v-model="pw.current" type="password" autocomplete="current-password" class="w-full" />
            </UFormField>
            <UFormField :label="t('account.password.new')" :error="pwProblem && pw.next.length < MIN ? pwProblem : undefined">
              <UInput v-model="pw.next" type="password" autocomplete="new-password" class="w-full" />
            </UFormField>
            <UFormField :label="t('setup.pw.repeat')" :error="pwProblem && pw.next.length >= MIN ? pwProblem : undefined">
              <UInput v-model="pw.confirm" type="password" autocomplete="new-password" class="w-full" />
            </UFormField>
            <div class="flex justify-end">
              <UButton type="submit" :loading="pwBusy" :disabled="!pwReady" :label="t('account.password.save')" />
            </div>
          </form>
        </section>

        <!-- Sessions -->
        <section>
          <div class="flex items-end justify-between gap-4">
            <div>
              <h2 class="text-lg font-semibold">{{ t('account.sessions.title') }}</h2>
              <p class="mt-1 text-sm text-muted">{{ t('account.sessions.intro') }}</p>
            </div>
            <UButton v-if="sessions.length > 1" color="neutral" variant="outline" size="sm" :label="t('account.sessions.endOthers')" @click="revokeOthers" />
          </div>
          <ul class="mt-4 divide-y divide-default rounded-xl border border-default">
            <li v-for="s in sessions" :key="s.id" class="flex items-center gap-3 px-4 py-3">
              <UIcon :name="/iOS|Android/.test(describeAgent(s.agent)) ? 'i-lucide-smartphone' : 'i-lucide-monitor'" class="size-5 shrink-0 text-muted" />
              <div class="min-w-0 flex-1">
                <p class="font-medium">
                  {{ describeAgent(s.agent) }}
                  <UBadge v-if="s.current" color="primary" variant="subtle" size="sm" class="ml-1" :label="t('account.sessions.thisDevice')" />
                </p>
                <p class="truncate text-xs text-muted">
                  {{ s.ip ?? '?' }} · {{ t('account.sessions.signedIn', { when: formatWhen(s.created) }) }} · {{ t('account.sessions.lastSeen', { when: formatWhen(s.last_seen) }) }}
                </p>
              </div>
              <UButton v-if="!s.current" color="neutral" variant="ghost" size="sm" :label="t('account.sessions.end')" @click="revoke(s)" />
            </li>
          </ul>
        </section>
      </div>
    </template>
  </UDashboardPanel>
</template>
