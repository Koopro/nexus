<script setup lang="ts">
import type { WakeWidget } from '~/composables/useDashboard'
import type { WakeTarget } from '~/composables/useWake'

/** One-click Wake-on-LAN for saved devices. */
const props = defineProps<{ widget: WakeWidget; editing?: boolean }>()
const { t } = useI18n()
const { data, load, wakeTarget } = useWake()
onMounted(() => {
  if (!data.value) load().catch(() => {})
})

const list = computed(() => {
  const all = [...(data.value?.targets ?? [])].sort((a, b) => a.name.localeCompare(b.name))
  const pick = props.widget.targets ?? []
  return pick.length ? all.filter((x) => pick.includes(x.id)) : all
})
const busy = ref<string | null>(null)
const done = ref<string | null>(null)
async function wake(x: WakeTarget) {
  if (props.editing) return
  busy.value = x.id
  const ok = await wakeWithToast(x.name, () => wakeTarget(x.id))
  busy.value = null
  if (ok) {
    done.value = x.id
    setTimeout(() => (done.value = null), 2500)
  }
}
</script>

<template>
  <div class="flex h-full flex-col p-4">
    <h3 class="text-xs font-medium tracking-wide text-muted uppercase">{{ widget.title || t('wake.widget.title') }}</h3>
    <ul v-if="list.length" class="mt-2 min-h-0 flex-1 space-y-0.5 overflow-y-auto">
      <li v-for="x in list" :key="x.id" class="-mx-2 flex items-center gap-2 rounded-md px-2 py-1 transition-colors hover:bg-elevated">
        <UIcon :name="x.node ? 'i-lucide-server' : 'i-lucide-monitor'" class="size-4 shrink-0 text-muted" />
        <span class="min-w-0 flex-1">
          <span class="block truncate text-sm">{{ x.name }}</span>
          <span v-if="x.schedule?.enabled && widget.h > 2" class="block truncate text-xs text-dimmed">{{ scheduleText(x.schedule) }}</span>
        </span>
        <UButton
          :icon="done === x.id ? 'i-lucide-check' : 'i-lucide-sunrise'"
          size="xs"
          :color="done === x.id ? 'success' : 'neutral'"
          variant="soft"
          :loading="busy === x.id"
          :disabled="editing"
          :aria-label="t('wake.wakeName', { name: x.name })"
          :label="widget.w > 2 ? t('wake.wake') : undefined"
          data-no-drag
          @click="wake(x)"
        />
      </li>
    </ul>
    <div v-else-if="data" class="mt-2 text-sm text-dimmed">
      {{ t('wake.widget.empty') }}
      <NuxtLink v-if="!editing" to="/wake" class="text-primary hover:underline">{{ t('wake.widget.setUp') }}</NuxtLink>
    </div>
  </div>
</template>
