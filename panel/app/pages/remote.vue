<script setup lang="ts">
import type { RemoteStatus } from '~/composables/types'

/** Reaching Nexus from outside the home, through Tailscale. One button, then a sign-in. */
const { t, locale } = useI18n()
const { can } = useMe()
const data = usePolling(() => api<RemoteStatus>('/api/nodes/local/remote'), 3000)
const s = computed(() => data.data.value)

const busy = ref(false)
const error = ref('')
async function start() {
  busy.value = true
  error.value = ''
  try {
    await api('/api/nodes/local/remote', { method: 'POST' })
    await data.refresh()
  } catch (e) {
    error.value = apiError(e)
  } finally {
    busy.value = false
  }
}
const address = computed(() => (s.value?.ip ? `http://${s.value.name ?? s.value.ip}:${s.value.port}` : ''))
const expires = computed(() => {
  const d = new Date(s.value?.expires ?? '')
  return Number.isNaN(d.getTime()) ? '' : d.toLocaleDateString(locale.value, { dateStyle: 'long' })
})
const copied = ref(false)
async function copy() {
  copied.value = await copyText(address.value)
  setTimeout(() => (copied.value = false), 1500)
}
const failed = computed(() => error.value || (s.value?.step === 'off' && s.value.error) || '')
const headline = computed(() => {
  if (!s.value) return ''
  const { step, open } = s.value
  return t(`remote.${open ? 'open' : step}`)
})
const dockerCommand = 'curl -fsSL https://tailscale.com/install.sh | sh && sudo tailscale up --accept-dns=false'
</script>

<template>
  <UDashboardPanel id="remote">
    <template #header>
      <UDashboardNavbar :title="t('remote.title')">
        <template #leading><UDashboardSidebarCollapse /></template>
      </UDashboardNavbar>
    </template>
    <template #body>
      <div class="mx-auto w-full max-w-2xl space-y-6 py-2">
        <UAlert v-if="data.error.value && !s" color="error" variant="subtle" icon="i-lucide-circle-alert" :title="data.error.value" />
        <template v-if="s">
          <div role="status">
            <h2 class="flex items-center gap-2 text-2xl font-semibold tracking-tight">
              <UIcon v-if="s.step === 'starting' || s.step === 'installing'" name="i-lucide-loader-circle" class="size-5 shrink-0 animate-spin text-muted" />
              <StatusDot v-else :status="s.open ? 'error' : s.step === 'on' ? 'ok' : 'idle'" />
              {{ headline }}
            </h2>
            <p class="mt-2 text-muted">
              {{ t(s.open ? 'remote.openText' : s.step === 'on' ? 'remote.onText' : s.step === 'login' ? 'remote.loginText' : s.step === 'off' ? 'remote.intro' : 'remote.installingHint') }}
            </p>
          </div>
          <pre v-if="s.open" class="select-all overflow-x-auto rounded-lg bg-elevated px-3 py-2 font-mono text-xs">sudo nexusctl private</pre>

          <UButton v-else-if="s.step === 'login' && s.login" :to="s.login" target="_blank" rel="noopener noreferrer" size="lg" :label="t('remote.loginButton')" trailing-icon="i-lucide-external-link" />

          <template v-else-if="s.step === 'off'">
            <ul class="list-disc space-y-1.5 pl-5">
              <li v-for="i in 3" :key="i">{{ t(`remote.how${i}`) }}</li>
            </ul>
            <template v-if="s.container">
              <p>{{ t('remote.container') }}</p>
              <pre class="select-all overflow-x-auto rounded-lg bg-elevated px-3 py-2 font-mono text-xs">{{ dockerCommand }}</pre>
            </template>
            <div v-else>
              <UButton size="lg" :label="t('remote.start')" :loading="busy" :disabled="!can('admin')" @click="start" />
              <p class="mt-2 text-sm text-muted">{{ t('remote.startNote') }}</p>
            </div>
            <UAlert v-if="failed" color="error" variant="subtle" icon="i-lucide-circle-alert" :title="t('remote.failed')" :description="failed" />
          </template>

          <template v-else-if="s.step === 'on'">
            <UAlert v-if="s.blocked" color="warning" variant="subtle" icon="i-lucide-triangle-alert" :title="t('remote.blocked')" />
            <ol class="list-decimal space-y-4 pl-5">
              <li>
                {{ t('remote.step1') }}
                <div><a href="https://tailscale.com/download" target="_blank" rel="noopener noreferrer" class="text-primary hover:underline">{{ t('remote.download') }}</a></div>
              </li>
              <li>
                {{ t('remote.step2') }}
                <div class="mt-2 flex items-center gap-1 rounded-lg bg-elevated px-3 py-2">
                  <span class="min-w-0 flex-1 select-all break-all font-mono text-sm">{{ address }}</span>
                  <UButton size="xs" color="neutral" variant="ghost" :icon="copied ? 'i-lucide-check' : 'i-lucide-copy'" :aria-label="t('remote.copy')" @click="copy" />
                </div>
              </li>
            </ol>
            <p class="text-sm text-muted">{{ t('remote.work') }}</p>
            <UAlert
              v-if="expires"
              color="warning"
              variant="subtle"
              icon="i-lucide-clock"
              :title="t('remote.expires', { date: expires })"
              :actions="[{ label: t('remote.machines'), to: 'https://console.tailscale.com/admin/machines', target: '_blank', color: 'neutral', variant: 'outline' }]"
            />
          </template>
        </template>
      </div>
    </template>
  </UDashboardPanel>
</template>
