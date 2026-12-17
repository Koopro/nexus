<script setup lang="ts">
import type { NetworkMap } from '~/composables/network'

/** Shown on the overview until the setup guide is finished or hidden. */
const { status, setGuideDone } = useSetup()
const { nodes } = useNodes()
const map = ref<NetworkMap | null>(null)

onMounted(async () => {
  map.value = await api<NetworkMap>(nodePath('local', 'network')).catch(() => null)
})

const items = computed(() => [
  { done: true, label: 'Choose a panel password', to: undefined },
  { done: nodes.value.length > 1, label: 'Connect your Pi, NAS or other servers', to: '/setup?step=machines' },
  {
    done: !!map.value?.last_scan,
    label: map.value?.enabled === false ? 'Network discovery is off' : 'Scan your network',
    to: '/setup?step=network',
  },
  { done: false, label: 'Check how your setup is protected', to: '/setup?step=security' },
])
const doneCount = computed(() => items.value.filter((i) => i.done).length)
</script>

<template>
  <section v-if="status && status.guide_done === false" class="rounded-xl border border-default p-5">
    <div class="flex items-start justify-between gap-4">
      <div>
        <h2 class="font-semibold">Finish setting up Nexus</h2>
        <p class="mt-0.5 text-sm text-muted"><span class="num">{{ doneCount }}</span> of {{ items.length }} done</p>
      </div>
      <div class="flex shrink-0 gap-1">
        <UButton to="/setup" label="Continue setup" size="sm" />
        <UButton label="Hide" size="sm" color="neutral" variant="ghost" @click="setGuideDone(true)" />
      </div>
    </div>
    <ul class="mt-4 grid gap-1 sm:grid-cols-2">
      <li v-for="i in items" :key="i.label">
        <component
          :is="i.to && !i.done ? resolveComponent('NuxtLink') : 'div'"
          :to="i.to && !i.done ? i.to : undefined"
          class="flex items-center gap-2.5 rounded-lg px-2 py-1.5 text-sm"
          :class="i.to && !i.done ? 'transition-colors hover:bg-elevated/60' : ''"
        >
          <UIcon :name="i.done ? 'i-lucide-circle-check' : 'i-lucide-circle'" class="size-4 shrink-0" :class="i.done ? 'text-primary' : 'text-dimmed'" />
          <span :class="i.done ? 'text-muted line-through decoration-dimmed' : ''">{{ i.label }}</span>
        </component>
      </li>
    </ul>
  </section>
</template>
