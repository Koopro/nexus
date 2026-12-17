<script setup lang="ts">
const { nodes, refresh } = useNodes()
const { list } = useFleet()
const toast = useToast()

const form = reactive({ name: '', url: '', token: '' })
const busy = ref(false)
const error = ref<string | null>(null)
const removing = ref<string | null>(null)
const showForm = ref(false)

// The network map links here with ?add=1&url=…&name=… for a Nexus agent it found.
const route = useRoute()
if (route.query.add) {
  form.name = String(route.query.name ?? '')
  form.url = String(route.query.url ?? '')
  showForm.value = true
}

watch(
  () => nodes.value.length,
  (n) => {
    // 0 means the list has not loaded yet; 1 is the hub alone, so open the form to add the first machine.
    if (n === 1) showForm.value = true
  },
  { immediate: true },
)

function normalizedUrl() {
  const u = form.url.trim()
  if (!u) return u
  const withScheme = /^https?:\/\//.test(u) ? u : `http://${u}`
  return /:\d+(\/|$)/.test(withScheme.replace(/^https?:\/\//, '')) ? withScheme : `${withScheme.replace(/\/$/, '')}:8790`
}

async function add() {
  busy.value = true
  error.value = null
  try {
    await api('/api/nodes', { method: 'POST', body: { ...form, url: normalizedUrl() } })
    toast.add({ title: `${form.name} is connected`, color: 'success', icon: 'i-lucide-circle-check' })
    Object.assign(form, { name: '', url: '', token: '' })
    showForm.value = false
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
    toast.add({ title: 'Could not remove machine', description: apiError(e), color: 'error' })
  } finally {
    removing.value = null
  }
}
const stateOf = (id: string) => list.value.find((s) => s.node.id === id)

const installCmd = 'sudo ./scripts/install.sh agent'
const copied = ref(false)
async function copyCmd() {
  await navigator.clipboard?.writeText(installCmd).catch(() => {})
  copied.value = true
  setTimeout(() => (copied.value = false), 1500)
}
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
          <ol class="mt-2 list-inside list-decimal space-y-1 text-sm text-muted">
            <li>
              On the Pi or NAS, run
              <span class="inline-flex items-center gap-0.5 rounded bg-elevated pl-1.5 align-middle">
                <code class="font-mono text-xs text-default">{{ installCmd }}</code>
                <UTooltip :text="copied ? 'Copied' : 'Copy command'">
                  <UButton size="xs" color="neutral" variant="link" :icon="copied ? 'i-lucide-check' : 'i-lucide-copy'" aria-label="Copy install command" @click="copyCmd" />
                </UTooltip>
              </span>
            </li>
            <li>It prints an address and a token. Enter them here.</li>
          </ol>
          <form class="mt-5 space-y-4" @submit.prevent="add">
            <UFormField label="Name">
              <UInput v-model="form.name" placeholder="Raspberry Pi" class="w-full" autofocus />
            </UFormField>
            <UFormField label="Address" :hint="form.url.trim() ? `Connects to ${normalizedUrl()}` : 'Port 8790 is added if you leave it out'" :ui="{ hint: 'font-mono text-xs' }">
              <UInput v-model="form.url" placeholder="192.168.1.50" class="w-full font-mono" />
            </UFormField>
            <UFormField label="Token">
              <UInput v-model="form.token" type="password" placeholder="64 characters from the install output" class="w-full font-mono" />
            </UFormField>
            <UAlert v-if="error" color="error" variant="subtle" :title="error" icon="i-lucide-circle-alert" />
            <div class="flex gap-2">
              <UButton type="submit" :loading="busy" :disabled="!form.name || !form.token || !form.url" :label="busy ? 'Testing connection…' : 'Connect'" />
              <UButton v-if="nodes.length > 1" color="neutral" variant="ghost" label="Cancel" @click="showForm = false" />
            </div>
          </form>
        </section>
      </div>
    </template>
  </UDashboardPanel>
</template>
