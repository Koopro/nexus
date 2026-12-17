<script setup lang="ts">
definePageMeta({ layout: false })
const { t } = useI18n()

const password = ref('')
const error = ref<string | null>(null)
const busy = ref(false)

async function submit() {
  busy.value = true
  error.value = null
  try {
    await $fetch('/api/auth/login', { method: 'POST', body: { password: password.value } })
    useState('authed').value = true
    await navigateTo('/')
  } catch (e) {
    error.value = apiError(e)
  } finally {
    busy.value = false
  }
}
</script>

<template>
  <div class="flex min-h-dvh items-center justify-center p-4">
    <div class="w-full max-w-sm">
      <div class="flex items-center justify-between">
        <img src="/favicon.svg" alt="" class="size-10" />
        <LanguageSwitch />
      </div>
      <h1 class="mt-6 text-2xl font-semibold tracking-tight">{{ t('login.title') }}</h1>
      <p class="mt-1 text-muted">{{ t('login.tagline') }}</p>
      <form class="mt-8 space-y-4" @submit.prevent="submit">
        <UFormField :label="t('login.password')">
          <UInput v-model="password" type="password" autocomplete="current-password" autofocus size="lg" class="w-full" />
        </UFormField>
        <UAlert v-if="error" color="error" variant="subtle" :title="error" icon="i-lucide-circle-alert" />
        <UButton type="submit" block size="lg" :loading="busy" :disabled="!password" :label="busy ? t('login.signingIn') : t('login.signIn')" />
      </form>
    </div>
  </div>
</template>
