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
    <UCard class="w-full max-w-sm">
      <template #header>
        <div class="flex items-center gap-3">
          <img src="/favicon.svg" alt="" class="size-8" />
          <div>
            <h1 class="text-lg font-semibold">Nexus</h1>
            <p class="text-sm text-muted">Sign in to your servers</p>
          </div>
        </div>
      </template>
      <form class="space-y-4" @submit.prevent="submit">
        <UFormField label="Password">
          <UInput v-model="password" type="password" autocomplete="current-password" autofocus class="w-full" />
        </UFormField>
        <UAlert v-if="error" color="error" variant="subtle" :title="error" icon="i-lucide-circle-alert" />
        <UButton type="submit" block :loading="busy" :disabled="!password" label="Sign in" />
      </form>
    </UCard>
  </div>
</template>
