<script setup lang="ts">
import type { AuditEntry } from '~/composables/useAccount'

definePageMeta({ role: 'admin' })

const { t, te } = useI18n()
const toast = useToast()
const { nodes } = useNodes()

const entries = ref<AuditEntry[]>([])
const loading = ref(true)
const more = ref(true)
// Reka's select can't hold an empty value, so '*' means everyone.
const user = ref<string>('*')
const PAGE = 100

async function load(append = false) {
  loading.value = true
  try {
    const q = new URLSearchParams({ limit: String(PAGE) })
    if (user.value !== '*') q.set('user', user.value)
    const last = entries.value[entries.value.length - 1]
    if (append && last) q.set('before', String(last.ts))
    const res = await api<{ entries: AuditEntry[] }>(`/api/audit?${q}`)
    entries.value = append ? [...entries.value, ...res.entries] : res.entries
    more.value = res.entries.length === PAGE
  } catch (e) {
    toast.add({ title: t('common.requestFailed'), description: apiError(e), color: 'error' })
  } finally {
    loading.value = false
  }
}
onMounted(() => load())
watch(user, () => load())

const people = ref<string[]>([])
onMounted(async () => {
  people.value = (await api<{ users: { username: string }[] }>('/api/users').catch(() => ({ users: [] }))).users.map((u) => u.username)
})
const userItems = computed(() => [{ label: t('audit.everyone'), value: '*' }, ...people.value.map((p) => ({ label: p, value: p }))])

/** "Restart container" from "POST /api/nodes/pi/containers/abc/restart", or the raw request. */
function describe(e: AuditEntry): { title: string; detail?: string } {
  if (e.action !== 'api' && e.action !== 'terminal') {
    const key = `audit.actions.${e.action.replace('2fa', 'tfa').replace(/\./g, '_')}`
    return { title: te(key) ? t(key) : e.action, detail: e.target }
  }
  const [method, path = ''] = (e.target ?? '').split(' ')
  const m = path.match(/^\/api\/nodes\/([^/]+)\/(.*)$/)
  const node = m?.[1] && (nodes.value.find((n) => n.id === m[1])?.name ?? m[1])
  const rest = m?.[2] ?? path.replace(/^\/api\/(v1\/)?/, '')
  if (e.action === 'terminal') {
    return { title: rest === 'shell' ? t('audit.actions.shell') : t('audit.actions.exec'), detail: node }
  }
  const last = rest.split('/').pop() ?? ''
  const verb = method === 'DELETE' ? t('audit.verbs.delete') : method === 'PUT' ? t('audit.verbs.change') : te(`audit.verbs.${last}`) ? t(`audit.verbs.${last}`) : method === 'POST' ? t('audit.verbs.create') : method
  return { title: `${verb} · ${rest}`, detail: node }
}
</script>

<template>
  <UDashboardPanel id="audit">
    <template #header>
      <UDashboardNavbar :title="t('audit.title')">
        <template #leading><UDashboardSidebarCollapse /></template>
        <template #right>
          <USelect v-model="user" :items="userItems" class="w-44" :aria-label="t('audit.filter')" />
          <UButton icon="i-lucide-refresh-cw" color="neutral" variant="ghost" :aria-label="t('audit.refresh')" @click="load()" />
        </template>
      </UDashboardNavbar>
    </template>
    <template #body>
      <div class="mx-auto w-full max-w-4xl space-y-6 py-2">
        <section>
          <p class="text-muted">{{ t('audit.intro') }}</p>
        </section>

        <p v-if="!loading && !entries.length" class="rounded-xl border border-dashed border-default p-8 text-center text-sm text-muted">{{ t('audit.empty') }}</p>

        <ul v-else class="divide-y divide-default rounded-xl border border-default">
          <li v-for="(e, i) in entries" :key="`${e.ts}-${i}`" class="flex items-start gap-3 px-4 py-2.5">
            <UIcon
              :name="e.ok ? 'i-lucide-circle-check' : 'i-lucide-circle-x'"
              class="mt-0.5 size-4 shrink-0"
              :class="e.ok ? 'text-dimmed' : 'text-error'"
            />
            <div class="min-w-0 flex-1">
              <p class="text-sm">
                <span class="font-medium">{{ e.user || '?' }}</span>
                <span class="text-muted"> · {{ describe(e).title }}</span>
                <span v-if="describe(e).detail" class="font-mono text-xs text-muted"> · {{ describe(e).detail }}</span>
              </p>
              <p v-if="e.action === 'api' || e.action === 'terminal'" class="truncate font-mono text-xs text-dimmed">
                {{ e.target }}<span v-if="e.status && !e.ok"> → {{ e.status }}</span>
              </p>
            </div>
            <div class="shrink-0 text-right text-xs text-muted">
              <p>{{ formatWhen(e.ts) }}</p>
              <p v-if="e.ip" class="font-mono text-dimmed">{{ e.ip }}</p>
            </div>
          </li>
        </ul>

        <div v-if="more && entries.length" class="flex justify-center">
          <UButton color="neutral" variant="outline" :loading="loading" :label="t('audit.more')" @click="load(true)" />
        </div>
      </div>
    </template>
  </UDashboardPanel>
</template>
