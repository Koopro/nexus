<script setup lang="ts">
const { nodes, refresh } = useNodes()
const toast = useToast()

const form = reactive({ name: '', url: 'http://', token: '' })
const busy = ref(false)
const error = ref<string | null>(null)
const removing = ref<string | null>(null)

async function add() {
  busy.value = true
  error.value = null
  try {
    await api('/api/nodes', { method: 'POST', body: form })
    toast.add({ title: `${form.name} added`, color: 'success', icon: 'i-lucide-circle-check' })
    Object.assign(form, { name: '', url: 'http://', token: '' })
    await refresh()
  } catch (e) {
    error.value = apiError(e)
  } finally {
    busy.value = false
  }
}

async function remove(id: string) {
  try {
    await api(`/api/nodes/${encodeURIComponent(id)}`, { method: 'DELETE' })
    await refresh()
  } catch (e) {
    toast.add({ title: 'Could not remove node', description: apiError(e), color: 'error' })
  } finally {
    removing.value = null
  }
}
</script>

<template>
  <UDashboardPanel id="settings">
    <template #header>
      <UDashboardNavbar title="Nodes">
        <template #leading><UDashboardSidebarCollapse /></template>
      </UDashboardNavbar>
    </template>
    <template #body>
      <div class="mx-auto w-full max-w-3xl space-y-6">
        <UCard>
          <template #header>
            <h2 class="font-semibold">Connected nodes</h2>
          </template>
          <ul class="divide-y divide-default">
            <li v-for="n in nodes" :key="n.id" class="flex items-center gap-3 py-3">
              <UIcon :name="n.local ? 'i-lucide-server' : 'i-lucide-cpu'" class="size-5 text-muted" />
              <div class="min-w-0 flex-1">
                <p class="font-medium">{{ n.name }}</p>
                <p class="truncate text-sm text-muted">{{ n.local ? 'This machine (hub)' : n.url }}</p>
              </div>
              <template v-if="!n.local">
                <template v-if="removing === n.id">
                  <span class="text-sm text-muted">Remove?</span>
                  <UButton size="sm" color="error" label="Remove" @click="remove(n.id)" />
                  <UButton size="sm" color="neutral" variant="ghost" label="Cancel" @click="removing = null" />
                </template>
                <UButton v-else size="sm" color="neutral" variant="ghost" icon="i-lucide-trash-2" aria-label="Remove node" @click="removing = n.id" />
              </template>
            </li>
          </ul>
        </UCard>

        <UCard>
          <template #header>
            <h2 class="font-semibold">Add a node</h2>
            <p class="text-sm text-muted">
              Install Nexus on the other machine (agent only, no panel), then enter its address and the
              <code>agent_token</code> from its <code>/etc/nexus/nexus.toml</code>.
            </p>
          </template>
          <form class="space-y-4" @submit.prevent="add">
            <UFormField label="Name" help="Shown in the sidebar, e.g. Raspberry Pi">
              <UInput v-model="form.name" placeholder="Raspberry Pi" class="w-full" />
            </UFormField>
            <UFormField label="Address" help="The node's Nexus URL on your network">
              <UInput v-model="form.url" placeholder="http://192.168.1.50:8790" class="w-full" />
            </UFormField>
            <UFormField label="Agent token">
              <UInput v-model="form.token" type="password" class="w-full font-mono" />
            </UFormField>
            <UAlert v-if="error" color="error" variant="subtle" :title="error" icon="i-lucide-circle-alert" />
            <UButton type="submit" :loading="busy" :disabled="!form.name || !form.token || form.url.length < 10" icon="i-lucide-plus" label="Test and add" />
          </form>
        </UCard>
      </div>
    </template>
  </UDashboardPanel>
</template>
