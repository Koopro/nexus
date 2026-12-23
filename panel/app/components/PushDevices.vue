<script setup lang="ts">
/** Messages on this phone or browser, also while the panel is closed (Web Push). */
interface PushState { key: string; devices: { id: string; name: string; endpoint: string; created: number }[]; channel: boolean }
const { t } = useI18n()
const toast = useToast()
const { can } = useMe()

const state = ref<PushState | null>(null)
const mine = ref<string | null>(null)
const busy = ref(false)
const secure = window.isSecureContext
const supported = 'serviceWorker' in navigator && 'PushManager' in window && 'Notification' in window
const apple = /iPhone|iPad/.test(navigator.userAgent)
const on = computed(() => !!mine.value && !!state.value?.devices.some((d) => d.endpoint === mine.value))

async function load() {
  state.value = await api<PushState>('/api/push')
}
onMounted(async () => {
  await load().catch(() => {})
  if (!secure || !supported) return
  const reg = await navigator.serviceWorker.getRegistration()
  mine.value = (await reg?.pushManager.getSubscription())?.endpoint ?? null
})

function bytes(b64: string) {
  const s = atob(b64.replace(/-/g, '+').replace(/_/g, '/'))
  return Uint8Array.from(s, (c) => c.charCodeAt(0))
}
async function turnOn() {
  busy.value = true
  try {
    if ((await Notification.requestPermission()) !== 'granted') throw new Error(t('push.blocked'))
    await navigator.serviceWorker.register('/sw.js')
    const reg = await navigator.serviceWorker.ready
    // One made for another Nexus key would never deliver.
    await (await reg.pushManager.getSubscription())?.unsubscribe()
    const sub = (await reg.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: bytes(state.value!.key) })).toJSON()
    const res = await api<{ channel: boolean; created: boolean; error: string | null }>('/api/push', {
      method: 'POST',
      body: { endpoint: sub.endpoint, keys: sub.keys, name: describeAgent(navigator.userAgent) },
    })
    mine.value = sub.endpoint ?? null
    if (res.error) toast.add({ title: t('push.notSent'), description: res.error, color: 'warning' })
    else toast.add({ title: t('push.on'), description: t(res.created ? 'push.connected' : 'push.lookOut'), color: 'success' })
    await load()
  } catch (e) {
    toast.add({ title: t('push.failed'), description: apiError(e), color: 'error' })
  } finally {
    busy.value = false
  }
}
async function remove(d: PushState['devices'][number]) {
  try {
    await api(`/api/push/${d.id}`, { method: 'DELETE' })
    if (d.endpoint === mine.value) {
      const reg = await navigator.serviceWorker.getRegistration()
      await (await reg?.pushManager.getSubscription())?.unsubscribe()
      mine.value = null
    }
    await load()
  } catch (e) {
    toast.add({ title: t('common.requestFailed'), description: apiError(e), color: 'error' })
  }
}
</script>

<template>
  <section v-if="state">
    <h2 class="text-lg font-semibold">{{ t('push.title') }}</h2>
    <p class="mt-1 text-sm text-muted">{{ t('push.intro') }}</p>
    <div class="mt-4 space-y-3 rounded-xl border border-default p-4">
      <template v-if="!secure">
        <p class="text-sm">{{ t('push.https') }}</p>
        <template v-if="can('admin')">
          <p class="text-sm text-muted">{{ t('push.httpsHow') }}</p>
          <pre class="overflow-x-auto rounded-lg bg-elevated px-3 py-2 font-mono text-xs select-all">sudo tailscale serve --bg 8790</pre>
        </template>
      </template>
      <p v-else-if="!supported" class="text-sm">{{ t(apple ? 'push.apple' : 'push.unsupported') }}</p>
      <div v-else-if="!on" class="flex flex-wrap items-center gap-3">
        <p class="mr-auto text-sm text-muted">{{ t('push.off') }}</p>
        <UButton icon="i-lucide-bell-ring" :label="t('push.turnOn')" :loading="busy" @click="turnOn" />
      </div>
      <p v-else-if="!state.channel" class="text-sm text-warning">{{ t('push.noChannel') }}</p>
      <ul v-if="state.devices.length" class="divide-y divide-default">
        <li v-for="d in state.devices" :key="d.id" class="flex items-center gap-3 py-2 first:pt-0 last:pb-0">
          <UIcon :name="/iOS|Android/.test(d.name) ? 'i-lucide-smartphone' : 'i-lucide-monitor'" class="size-5 shrink-0 text-muted" />
          <p class="min-w-0 flex-1 truncate">
            {{ d.name || '?' }}
            <UBadge v-if="d.endpoint === mine" color="primary" variant="subtle" size="sm" class="ml-1" :label="t('account.sessions.thisDevice')" />
          </p>
          <UButton color="neutral" variant="ghost" size="sm" :label="t('push.turnOff')" @click="remove(d)" />
        </li>
      </ul>
    </div>
  </section>
</template>
