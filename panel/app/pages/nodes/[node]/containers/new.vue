<script setup lang="ts">
import type { ContainerSpec, NetworkRow } from '~/composables/docker'

/** Create a container, or edit or duplicate one (?edit=<id>, ?copy=<id>). */
const route = useRoute()
const node = computed(() => String(route.params.node))
const editId = computed(() => (typeof route.query.edit === 'string' ? route.query.edit : null))
const copyId = computed(() => (typeof route.query.copy === 'string' ? route.query.copy : null))
const sourceId = computed(() => editId.value ?? copyId.value)
const { t } = useI18n()
const toast = useToast()
const runner = useJobRunner(node)

const blank = (): ContainerSpec => ({
  name: '',
  image: '',
  command: '',
  env: [],
  ports: [],
  mounts: [],
  restart: 'unless-stopped',
  network: 'bridge',
  extra_networks: [],
  labels: {},
  memory_mb: 0,
  cpus: 0,
  privileged: false,
  hostname: '',
  user: '',
})
const spec = ref<ContainerSpec>(blank())
const envText = ref('')
const labelsText = ref('')
const pull = ref(false)
const start = ref(true)
const originalName = ref('')
const composeStack = ref<string | null>(null)
const loadError = ref<string | null>(null)
const loading = ref(false)
const error = ref<string | null>(null)
const busy = ref(false)

const networks = ref<string[]>([])
onMounted(async () => {
  const nets = await api<NetworkRow[]>(nodePath(node.value, 'networks')).catch(() => [])
  networks.value = nets.map((n) => n.name)
})
const networkItems = computed(() => [...new Set(['bridge', 'host', 'none', ...networks.value, spec.value.network].filter(Boolean))])
const extraItems = computed(() => networks.value.filter((n) => !['host', 'none', spec.value.network].includes(n)))

watch(
  sourceId,
  async (id) => {
    if (!id) return
    loading.value = true
    try {
      const res = await api<{ spec: ContainerSpec; compose_project: string | null }>(nodePath(node.value, `containers/${id}/spec`))
      spec.value = res.spec
      originalName.value = res.spec.name
      composeStack.value = res.compose_project
      if (copyId.value) {
        spec.value.name = `${res.spec.name}-copy`
        // A copy can't take the same host ports.
        spec.value.ports = res.spec.ports.map((p) => ({ ...p, host: '' }))
      }
      envText.value = res.spec.env.join('\n')
      labelsText.value = Object.entries(res.spec.labels)
        .filter(([k]) => !k.startsWith('com.docker.compose.') || !copyId.value)
        .map(([k, v]) => `${k}=${v}`)
        .join('\n')
    } catch (e) {
      loadError.value = apiError(e)
    } finally {
      loading.value = false
    }
  },
  { immediate: true },
)

const title = computed(() =>
  editId.value ? t('docker.form.editTitle', { name: originalName.value }) : copyId.value ? t('docker.form.copyTitle', { name: originalName.value }) : t('docker.form.newTitle'),
)
const restartItems = computed(() => ['no', 'always', 'unless-stopped', 'on-failure'].map((v) => ({ value: v, label: t(`docker.form.restartOptions.${v}`) })))

function addPort() {
  spec.value.ports.push({ host_ip: '', host: '', container: '', protocol: 'tcp' })
}
function addMount() {
  spec.value.mounts.push({ source: '', target: '', read_only: false })
}

function build(): ContainerSpec {
  const labels: Record<string, string> = {}
  for (const l of splitLines(labelsText.value)) {
    const i = l.indexOf('=')
    if (i > 0) labels[l.slice(0, i).trim()] = l.slice(i + 1)
  }
  return {
    ...spec.value,
    env: splitLines(envText.value),
    labels,
    memory_mb: Math.max(0, Math.round(Number(spec.value.memory_mb) || 0)),
    cpus: Math.max(0, Number(spec.value.cpus) || 0),
  }
}

async function submit() {
  if (busy.value) return
  busy.value = true
  error.value = null
  const s = build()
  const name = s.name || s.image
  try {
    const path = editId.value ? `containers/${editId.value}/recreate` : 'containers'
    const body = editId.value ? { spec: s, pull: pull.value } : { spec: s, pull: pull.value, start: start.value }
    const res = await api<{ job: string }>(nodePath(node.value, path), { method: 'POST', body })
    runner.watchJob(res.job, (j) => {
      if (j.state === 'ok') {
        toast.add({ title: t('docker.form.createdToast', { name }), color: 'success', icon: 'i-lucide-circle-check', duration: 2500 })
        const id = (j.result?.id as string | undefined) ?? editId.value
        runner.open.value = false
        navigateTo(id ? `/nodes/${node.value}/containers/${id}` : `/nodes/${node.value}/containers`)
      }
    })
  } catch (e) {
    error.value = apiError(e)
  } finally {
    busy.value = false
  }
}
</script>

<template>
  <UDashboardPanel :id="`container-form-${node}`">
    <template #header>
      <UDashboardNavbar :ui="{ title: 'gap-2.5' }">
        <template #leading><UDashboardSidebarCollapse /></template>
        <template #title>
          <!-- Phones: a back arrow instead of the full trail, so the name has room. -->
          <UButton :to="`/nodes/${node}/containers`" icon="i-lucide-arrow-left" color="neutral" variant="ghost" size="sm" class="-ml-1.5 sm:hidden" :aria-label="t('node.tabs.containers')" />
          <NuxtLink :to="`/nodes/${node}/containers`" class="font-normal text-muted hover:text-default max-sm:hidden">{{ t('node.tabs.containers') }}</NuxtLink>
          <UIcon name="i-lucide-chevron-right" class="size-4 text-dimmed max-sm:hidden" />
          <span class="truncate">{{ title }}</span>
        </template>
      </UDashboardNavbar>
    </template>

    <template #body>
      <div class="mx-auto w-full max-w-4xl">
        <UAlert v-if="loadError" color="error" variant="subtle" icon="i-lucide-circle-alert" :title="loadError" />
        <USkeleton v-else-if="loading" class="h-96 rounded-xl" />
        <form v-else class="space-y-8" @submit.prevent="submit">
          <UAlert
            v-if="editId && composeStack"
            color="warning"
            variant="subtle"
            icon="i-lucide-layers"
            :description="t('docker.containers.composeNote', { stack: composeStack })"
            :actions="[{ label: t('docker.containers.openStack'), to: `/nodes/${node}/stacks/${composeStack}`, color: 'neutral', variant: 'outline' }]"
          />

          <section class="space-y-4">
            <h2 class="font-medium">{{ t('docker.form.basics') }}</h2>
            <div class="grid gap-4 sm:grid-cols-2">
              <UFormField :label="t('docker.form.image')" required>
                <UInput v-model="spec.image" :placeholder="t('docker.form.imagePlaceholder')" class="w-full font-mono" autofocus />
              </UFormField>
              <UFormField :label="t('docker.form.name')">
                <UInput v-model="spec.name" :placeholder="t('docker.form.namePlaceholder')" class="w-full font-mono" />
              </UFormField>
              <UFormField :label="t('docker.form.command')" :hint="t('docker.form.commandHint')" class="sm:col-span-2">
                <UInput v-model="spec.command" class="w-full font-mono" />
              </UFormField>
              <UFormField :label="t('docker.form.restart')">
                <USelect v-model="spec.restart" :items="restartItems" class="w-full" />
              </UFormField>
              <div class="flex flex-col justify-end gap-2 pb-1">
                <UCheckbox v-model="pull" :label="t('docker.form.pull')" :description="t('docker.form.pullHint')" />
              </div>
            </div>
          </section>

          <section class="space-y-3">
            <div>
              <h2 class="font-medium">{{ t('docker.form.ports') }}</h2>
              <p class="text-sm text-muted">{{ t('docker.form.portsHint') }}</p>
            </div>
            <div v-for="(p, i) in spec.ports" :key="i" class="flex items-center gap-2">
              <UInput v-model="p.host" :placeholder="t('docker.form.hostPort')" class="w-28 font-mono" inputmode="numeric" />
              <UIcon name="i-lucide-arrow-right" class="size-4 shrink-0 text-dimmed" />
              <UInput v-model="p.container" :placeholder="t('docker.form.containerPort')" class="w-28 font-mono" inputmode="numeric" />
              <USelect v-model="p.protocol" :items="['tcp', 'udp']" class="w-24" />
              <UButton color="neutral" variant="ghost" icon="i-lucide-x" :aria-label="t('docker.form.remove')" @click="spec.ports.splice(i, 1)" />
            </div>
            <UButton size="sm" color="neutral" variant="outline" icon="i-lucide-plus" :label="t('docker.form.addPort')" @click="addPort" />
          </section>

          <section class="space-y-3">
            <div>
              <h2 class="font-medium">{{ t('docker.form.volumes') }}</h2>
              <p class="text-sm text-muted">{{ t('docker.form.volumesHint') }}</p>
            </div>
            <div v-for="(m, i) in spec.mounts" :key="i" class="flex flex-wrap items-center gap-2">
              <UInput v-model="m.source" :placeholder="t('docker.form.source')" class="min-w-48 flex-1 font-mono" />
              <UIcon name="i-lucide-arrow-right" class="size-4 shrink-0 text-dimmed" />
              <UInput v-model="m.target" :placeholder="t('docker.form.target')" class="min-w-48 flex-1 font-mono" />
              <UCheckbox v-model="m.read_only" :label="t('docker.form.readOnly')" />
              <UButton color="neutral" variant="ghost" icon="i-lucide-x" :aria-label="t('docker.form.remove')" @click="spec.mounts.splice(i, 1)" />
            </div>
            <UButton size="sm" color="neutral" variant="outline" icon="i-lucide-plus" :label="t('docker.form.addVolume')" @click="addMount" />
          </section>

          <section class="space-y-3">
            <UFormField :label="t('docker.form.env')" :help="t('docker.form.envHint')">
              <UTextarea v-model="envText" :rows="4" autoresize spellcheck="false" placeholder="TZ=Europe/Berlin" class="w-full" :ui="{ base: 'font-mono text-[13px]' }" />
            </UFormField>
          </section>

          <section class="grid gap-4 sm:grid-cols-2">
            <UFormField :label="t('docker.form.network')" :help="t('docker.form.networkHint')">
              <USelect v-model="spec.network" :items="networkItems" class="w-full" />
            </UFormField>
            <UFormField v-if="!['host', 'none'].includes(spec.network) && !spec.network.startsWith('container:')" :label="t('docker.form.extraNetworks')">
              <USelectMenu v-model="spec.extra_networks" :items="extraItems" multiple class="w-full" />
            </UFormField>
          </section>

          <UCollapsible class="rounded-xl border border-default">
            <UButton color="neutral" variant="ghost" block class="justify-between px-4 py-3" trailing-icon="i-lucide-chevron-down" :label="t('docker.form.advanced')" />
            <template #content>
              <div class="grid gap-4 border-t border-default p-4 sm:grid-cols-2">
                <UFormField :label="t('docker.form.memory')" :help="t('docker.form.zeroNone')">
                  <UInput v-model.number="spec.memory_mb" type="number" min="0" class="w-full" />
                </UFormField>
                <UFormField :label="t('docker.form.cpus')" :help="t('docker.form.zeroNone')">
                  <UInput v-model.number="spec.cpus" type="number" min="0" step="0.25" class="w-full" />
                </UFormField>
                <UFormField :label="t('docker.form.hostname')">
                  <UInput v-model="spec.hostname" class="w-full font-mono" />
                </UFormField>
                <UFormField :label="t('docker.form.user')">
                  <UInput v-model="spec.user" class="w-full font-mono" placeholder="1000:1000" />
                </UFormField>
                <UFormField :label="t('docker.form.labels')" :help="t('docker.form.labelsHint')" class="sm:col-span-2">
                  <UTextarea v-model="labelsText" :rows="3" autoresize spellcheck="false" class="w-full" :ui="{ base: 'font-mono text-[13px]' }" />
                </UFormField>
                <UCheckbox v-model="spec.privileged" color="error" :label="t('docker.form.privileged')" :description="t('docker.form.privilegedHint')" class="sm:col-span-2" />
              </div>
            </template>
          </UCollapsible>

          <UAlert v-if="error" color="error" variant="subtle" icon="i-lucide-circle-alert" :description="error" />
          <div class="flex flex-wrap items-center gap-4 border-t border-default pt-5">
            <UButton type="submit" :icon="editId ? 'i-lucide-refresh-cw' : 'i-lucide-plus'" :label="editId ? t('docker.form.applyBtn') : t('docker.form.createBtn')" :loading="busy" :disabled="!spec.image.trim()" />
            <UCheckbox v-if="!editId" v-model="start" :label="t('docker.form.start')" />
            <p v-else class="text-sm text-muted">{{ t('docker.form.applyNote') }}</p>
          </div>
        </form>
      </div>
      <JobModal v-model:open="runner.open.value" :node="node" :job="runner.job.value" @finished="runner.finished" />
    </template>
  </UDashboardPanel>
</template>
