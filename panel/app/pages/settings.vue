<script setup lang="ts">
const { nodes, refresh } = useNodes()
const { list } = useFleet()
const toast = useToast()

const removing = ref<string | null>(null)
const showForm = ref(false)

// The network map links here with ?add=1&url=…&name=… for a Nexus agent it found.
const route = useRoute()
const prefill = { name: route.query.name ? String(route.query.name) : undefined, url: route.query.url ? String(route.query.url) : undefined }
if (route.query.add) showForm.value = true

watch(
  () => nodes.value.length,
  (n) => {
    // 0 means the list has not loaded yet; 1 is the hub alone, so open the form to add the first machine.
    if (n === 1) showForm.value = true
  },
  { immediate: true },
)

async function remove(id: string) {
  try {
    await api(`/api/nodes/${encodeURIComponent(id)}`, { method: 'DELETE' })
    await refresh()
  } catch (e) {
    toast.add({ title: 'Could not remove machine', description: apiError(e), color: 'error' })
  } finally {
    removing.value = null
  }
}
const stateOf = (id: string) => list.value.find((s) => s.node.id === id)

</script>

<template>
  <UDashboardPanel id="settings">
    <template #header>
      <UDashboardNavbar title="Machines">
        <template #leading><UDashboardSidebarCollapse /></template>
      </UDashboardNavbar>
    </template>
    <template #body>
      <div class="mx-auto w-full max-w-2xl space-y-8 py-2">
        <section>
          <h1 class="text-2xl font-semibold tracking-tight">Machines</h1>
          <p class="mt-1 text-muted">Everything this hub controls. Each machine runs its own copy of Nexus.</p>

          <ul class="mt-5 divide-y divide-default rounded-xl border border-default">
            <li v-for="n in nodes" :key="n.id" class="flex items-center gap-3 px-4 py-3">
              <StatusDot
                :status="stateOf(n.id)?.loading ? 'loading' : stateOf(n.id)?.error ? 'error' : 'ok'"
                :label="stateOf(n.id)?.error ? 'Unreachable' : 'Online'"
              />
              <div class="min-w-0 flex-1">
                <p class="font-medium">{{ n.name }}</p>
                <p v-if="n.local" class="truncate text-xs text-muted">This machine · serves the panel</p>
                <p v-else class="truncate font-mono text-xs text-muted">{{ n.url }}</p>
              </div>
              <template v-if="!n.local">
                <template v-if="removing === n.id">
                  <span class="text-sm text-muted">Disconnect?</span>
                  <UButton size="sm" color="error" label="Disconnect" @click="remove(n.id)" />
                  <UButton size="sm" color="neutral" variant="ghost" label="Keep" @click="removing = null" />
                </template>
                <UTooltip v-else text="Disconnect from this hub">
                  <UButton size="sm" color="neutral" variant="ghost" icon="i-lucide-unlink" :aria-label="`Disconnect ${n.name}`" @click="removing = n.id" />
                </UTooltip>
              </template>
            </li>
          </ul>
          <UButton v-if="!showForm" class="mt-3" icon="i-lucide-plus" label="Add a machine" color="neutral" variant="outline" @click="showForm = true" />
        </section>

        <section v-if="showForm" class="rounded-xl border border-default p-6">
          <h2 class="font-semibold">Add a machine</h2>
          <p class="mt-1 text-sm text-muted">Every Pi, NAS or server you want to see here runs its own copy of Nexus, without the panel.</p>
          <AddMachine class="mt-4" :initial-name="prefill.name" :initial-url="prefill.url" :installed="!!route.query.add" :cancelable="nodes.length > 1" @added="showForm = false" @cancel="showForm = false" />
        </section>
      </div>
    </template>
  </UDashboardPanel>
</template>
