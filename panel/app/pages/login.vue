<script setup lang="ts">
import type { User } from '~/composables/useAccount'

definePageMeta({ layout: false })
const { t } = useI18n()
const { me } = useMe()

const username = ref('')
const password = ref('')
const code = ref('')
// Set after the password when the account has two-factor sign-in on.
const challenge = ref<string | null>(null)
const useRecovery = ref(false)
const error = ref<string | null>(null)
const busy = ref(false)

type LoginReply = { ok?: boolean; user?: User; two_factor?: boolean; challenge?: string }

async function done(res: LoginReply) {
  me.value = res.user ?? null
  useState('authed').value = true
  await navigateTo('/')
}

async function submit() {
  busy.value = true
  error.value = null
  try {
    const res = await $fetch<LoginReply>('/api/auth/login', {
      method: 'POST',
      body: { username: username.value.trim(), password: password.value },
    })
    if (res.two_factor && res.challenge) {
      challenge.value = res.challenge
      password.value = ''
      return
    }
    await done(res)
  } catch (e) {
    error.value = apiError(e)
  } finally {
    busy.value = false
  }
}

async function submitCode() {
  busy.value = true
  error.value = null
  try {
    const res = await $fetch<LoginReply>('/api/auth/login/2fa', {
      method: 'POST',
      body: { challenge: challenge.value, code: code.value.trim() },
    })
    await done(res)
  } catch (e) {
    error.value = apiError(e)
    code.value = ''
    // An expired or used-up challenge means starting over with the password.
    if ((e as { statusCode?: number }).statusCode === 401 && /expired/.test(String((e as { data?: { error?: string } }).data?.error))) {
      challenge.value = null
    }
  } finally {
    busy.value = false
  }
}

function back() {
  challenge.value = null
  code.value = ''
  error.value = null
  useRecovery.value = false
}

// Six digits from the app sign in by themselves.
watch(code, (c) => {
  if (!useRecovery.value && /^\d{6}$/.test(c.trim()) && !busy.value) submitCode()
})
</script>

<template>
  <div class="flex min-h-dvh items-center justify-center p-4">
    <div class="w-full max-w-sm">
      <div class="flex items-center justify-between">
        <img src="/favicon.svg" alt="" class="size-10" />
        <LanguageSwitch />
      </div>

      <template v-if="!challenge">
        <h1 class="mt-6 text-2xl font-semibold tracking-tight">{{ t('login.title') }}</h1>
        <p class="mt-1 text-muted">{{ t('login.tagline') }}</p>
        <form class="mt-8 space-y-4" @submit.prevent="submit">
          <UFormField :label="t('login.username')">
            <UInput v-model="username" autocomplete="username" autocapitalize="none" spellcheck="false" autofocus size="lg" class="w-full" />
          </UFormField>
          <UFormField :label="t('login.password')">
            <UInput v-model="password" type="password" autocomplete="current-password" size="lg" class="w-full" />
          </UFormField>
          <UAlert v-if="error" color="error" variant="subtle" :title="error" icon="i-lucide-circle-alert" />
          <UButton type="submit" block size="lg" :loading="busy" :disabled="!password" :label="busy ? t('login.signingIn') : t('login.signIn')" />
        </form>
      </template>

      <template v-else>
        <h1 class="mt-6 text-2xl font-semibold tracking-tight">{{ t('login.twoFactorTitle') }}</h1>
        <p class="mt-1 text-muted">{{ useRecovery ? t('login.recoveryText') : t('login.twoFactorText') }}</p>
        <form class="mt-8 space-y-4" @submit.prevent="submitCode">
          <UFormField :label="useRecovery ? t('login.recoveryCode') : t('login.code')">
            <UInput
              v-model="code"
              :placeholder="useRecovery ? 'XXXXX-XXXXX' : '123456'"
              :inputmode="useRecovery ? 'text' : 'numeric'"
              autocomplete="one-time-code"
              spellcheck="false"
              autofocus
              size="lg"
              class="w-full font-mono tracking-widest"
              :class="useRecovery ? 'uppercase' : ''"
            />
          </UFormField>
          <UAlert v-if="error" color="error" variant="subtle" :title="error" icon="i-lucide-circle-alert" />
          <UButton type="submit" block size="lg" :loading="busy" :disabled="!code.trim()" :label="busy ? t('login.signingIn') : t('login.verify')" />
          <div class="flex items-center justify-between text-sm">
            <UButton variant="link" color="neutral" class="px-0" icon="i-lucide-arrow-left" :label="t('common.back')" @click="back" />
            <UButton
              variant="link"
              class="px-0"
              :label="useRecovery ? t('login.useApp') : t('login.useRecovery')"
              @click="useRecovery = !useRecovery; code = ''"
            />
          </div>
        </form>
      </template>
    </div>
  </div>
</template>
