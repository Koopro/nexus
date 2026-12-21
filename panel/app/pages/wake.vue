<script setup lang="ts">
import type { WakeTarget } from '~/composables/useWake'

const { t } = useI18n()
const route = useRoute()
const router = useRouter()
const toast = useToast()
const { nodes } = useNodes()
const { data, load, remove, wakeTarget } = useWake()
const { error, loading } = usePolling(load, 15000)

const targets = computed(() => [...(data.value?.targets ?? [])].sort((a, b) => a.name.localeCompare(b.name)))
const scheduled = computed(() => targets.value.filter((x) => x.schedule?.enabled).length)

// Ticks so "woken 2 min ago" stays true.
const now = ref(Date.now())
let clock: ReturnType<typeof setInterval> | undefined
onMounted(() => (clock = setInterval(() => (now.value = Date.now()), 15000)))
onBeforeUnmount(() => clearInterval(clock))

const open = ref(false)
const editing = ref<Partial<WakeTarget> | null>(null)
function edit(x?: Partial<WakeTarget>) {
  editing.value = x ?? null
  open.value = true
}
// /wake?add=1&mac=…&ip=…&name=…&via=… comes from the network map.
onMounted(() => {
  const q = route.query
  if (q.add) {
    edit({ name: String(q.name ?? ''), mac: String(q.mac ?? ''), ip: q.ip ? String(q.ip) : null, via: q.via ? String(q.via) : null, port: 9 })
    router.replace({ query: {} })
  }
})

const busy = ref<string | null>(null)
async function wake(x: WakeTarget) {
  busy.value = x.id
  await wakeWithToast(x.name, () => wakeTarget(x.id))
  busy.value = null
}

const deleting = ref<WakeTarget | null>(null)
async function confirmDelete() {
  const x = deleting.value
  if (!x) return
  try {
    await remove(x.id)
  } catch (e) {
    toast.add({ title: t('wake.deleteFailed'), description: apiError(e), color: 'error' })
  }
  deleting.value = null
}

function viaText(x: WakeTarget) {
  if (!x.via) return t('wake.fromAuto')
  return t('wake.from', { via: nodes.value.find((n) => n.id === x.via)?.name ?? x.via })
}
function lastText(id: string) {
  const l = data.value?.last[id]
  if (!l) return null
  const when = relativeTime(l.at * 1000, now.value)
  if (!l.ok) return { ok: false, text: t('wake.lastFailed', { when }), detail: l.message ?? '' }
  return { ok: true, text: l.scheduled ? t('wake.lastScheduled', { when }) : t('wake.last', { when }), detail: l.via ? t('wake.sentVia', { via: l.via }) : '' }
}
function menu(x: WakeTarget) {
  return [
    [{ label: t('common.edit'), icon: 'i-lucide-pencil', onSelect: () => edit(x) }],
    [{ label: t('common.delete'), icon: 'i-lucide-trash-2', color: 'error' as const, onSelect: () => (deleting.value = x) }],
  ]
}
</script>

<template>
  <UDashboardPanel id="wake">
    <template #header>
      <UDashboardNavbar :title="t('wake.title')">
        <template #leading><UDashboardSidebarCollapse /></template>
        <template #right>
          <UButton icon="i-lucide-plus" :label="t('wake.add')" @click="edit()" />
        </template>
      </UDashboardNavbar>
    </template>

    <template #body>
      <div class="mx-auto w-full max-w-4xl py-2">
        <section>
          <h2 class="text-2xl font-semibold tracking-tight">
            <template v-if="!data">{{ t('common.loading') }}</template>
            <template v-else-if="!targets.length">{{ t('wake.headline.none') }}</template>
            <template v-else>{{ t('wake.headline.some', targets.length) }}</template>
          </h2>
          <p class="mt-1 text-muted">
            {{ t('wake.intro') }}
            <template v-if="scheduled"> {{ t('wake.scheduledCount', scheduled) }}</template>
          </p>
        </section>

        <UAlert v-if="error && !loading" class="mt-5" color="error" variant="subtle" icon="i-lucide-circle-x" :title="t('wake.loadFailed')" :description="error" />

        <ul v-if="targets.length" class="mt-6 divide-y divide-default overflow-hidden rounded-xl border border-default">
          <li v-for="x in targets" :key="x.id" class="flex flex-wrap items-center gap-x-4 gap-y-2 px-4 py-3.5">
            <span class="flex size-9 shrink-0 items-center justify-center rounded-lg bg-elevated">
              <UIcon :name="x.node ? 'i-lucide-server' : 'i-lucide-monitor'" class="size-4.5 text-muted" />
            </span>
            <div class="min-w-0 flex-1">
              <p class="flex items-center gap-2 truncate font-medium text-highlighted">
                <NuxtLink v-if="x.node" :to="`/nodes/${x.node}`" class="hover:underline">{{ x.name }}</NuxtLink>
                <template v-else>{{ x.name }}</template>
              </p>
              <p class="truncate text-sm text-muted">
                <span class="font-mono text-xs">{{ x.mac }}</span>
                <template v-if="x.ip"> · <span class="font-mono text-xs">{{ x.ip }}</span></template>
                · {{ viaText(x) }}
              </p>
              <p class="mt-0.5 flex flex-wrap gap-x-3 text-xs">
                <span v-if="x.schedule" class="inline-flex items-center gap-1" :class="x.schedule.enabled ? 'text-default' : 'text-dimmed line-through'">
                  <UIcon name="i-lucide-calendar-clock" class="size-3.5" />{{ scheduleText(x.schedule) }}
                </span>
                <span v-if="lastText(x.id)" class="inline-flex items-center gap-1" :class="lastText(x.id)!.ok ? 'text-muted' : 'text-error'" :title="lastText(x.id)!.detail">
                  <UIcon :name="lastText(x.id)!.ok ? 'i-lucide-check' : 'i-lucide-circle-alert'" class="size-3.5" />{{ lastText(x.id)!.text }}
                </span>
              </p>
            </div>
            <div class="flex items-center gap-1">
              <UButton icon="i-lucide-sunrise" :label="t('wake.wake')" size="sm" color="neutral" variant="outline" :loading="busy === x.id" @click="wake(x)" />
              <UDropdownMenu :items="menu(x)" :content="{ align: 'end' }">
                <UButton icon="i-lucide-ellipsis" size="sm" color="neutral" variant="ghost" :aria-label="t('wake.more')" />
              </UDropdownMenu>
            </div>
          </li>
        </ul>

        <div v-else-if="data" class="mt-6 rounded-xl border border-dashed border-default px-6 py-10 text-center">
          <UIcon name="i-lucide-sunrise" class="size-7 text-muted" />
          <p class="mt-3 font-medium">{{ t('wake.empty') }}</p>
          <p class="mx-auto mt-1 max-w-md text-sm text-muted">{{ t('wake.emptyHint') }}</p>
          <div class="mt-5 flex flex-wrap justify-center gap-2">
            <UButton to="/network" icon="i-lucide-network" color="neutral" variant="outline" :label="t('wake.pickFromMap')" />
            <UButton icon="i-lucide-plus" :label="t('wake.addByHand')" @click="edit()" />
          </div>
        </div>

        <div class="mt-8 rounded-xl bg-elevated/50 p-4 text-sm text-muted">
          <p class="font-medium text-default">{{ t('wake.howTitle') }}</p>
          <p class="mt-1">{{ t('wake.how') }}</p>
        </div>
      </div>

      <WakeForm v-model:open="open" :target="editing" />

      <UModal :open="!!deleting" :title="t('wake.deleteTitle', { name: deleting?.name ?? '' })" @update:open="(o) => { if (!o) deleting = null }">
        <template #body>
          <p class="text-sm text-muted">{{ t('wake.deleteNote') }}</p>
        </template>
        <template #footer>
          <div class="flex w-full justify-end gap-2">
            <UButton color="neutral" variant="ghost" :label="t('common.cancel')" @click="deleting = null" />
            <UButton color="error" :label="t('common.delete')" @click="confirmDelete" />
          </div>
        </template>
      </UModal>
    </template>
  </UDashboardPanel>
</template>
