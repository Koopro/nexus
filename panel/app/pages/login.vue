<script setup lang="ts">
definePageMeta({ layout: false })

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
      <img src="/favicon.svg" alt="" class="size-10" />
      <h1 class="mt-6 text-2xl font-semibold tracking-tight">Sign in to Nexus</h1>
      <p class="mt-1 text-muted">Your servers, one place.</p>
      <form class="mt-8 space-y-4" @submit.prevent="submit">
        <UFormField label="Password">
          <UInput v-model="password" type="password" autocomplete="current-password" autofocus size="lg" class="w-full" />
        </UFormField>
        <UAlert v-if="error" color="error" variant="subtle" :title="error" icon="i-lucide-circle-alert" />
        <UButton type="submit" block size="lg" :loading="busy" :disabled="!password" :label="busy ? 'Signing in…' : 'Sign in'" />
      </form>
    </div>
  </div>
</template>
