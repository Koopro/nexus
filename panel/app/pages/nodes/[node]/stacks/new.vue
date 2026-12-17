<script setup lang="ts">
const route = useRoute()
const node = computed(() => String(route.params.node))
const { t } = useI18n()
const toast = useToast()

const name = ref('')
const compose = ref('')
const env = ref('')
const deploy = ref(true)
const busy = ref(false)
const error = ref<string | null>(null)
const runner = useJobRunner(node)
const created = ref<string | null>(null)

const nameOk = computed(() => /^[a-z0-9][a-z0-9_-]{0,62}$/.test(name.value))

async function submit() {
  if (busy.value) return
  busy.value = true
  error.value = null
  try {
    const res = await api<{ name: string; job: string | null }>(nodePath(node.value, 'stacks'), {
      method: 'POST',
      body: { name: name.value, compose: compose.value, env: env.value, deploy: deploy.value },
    })
    created.value = res.name
    if (res.job) {
      runner.watchJob(res.job, () => {})
    } else {
      toast.add({ title: t('docker.stacks.saved'), color: 'success', icon: 'i-lucide-circle-check', duration: 2500 })
      await navigateTo(`/nodes/${node.value}/stacks/${res.name}`)
    }
  } catch (e) {
    error.value = apiError(e)
  } finally {
    busy.value = false
  }
}
watch(runner.open, (o) => {
  if (!o && created.value) navigateTo(`/nodes/${node.value}/stacks/${created.value}`)
})
</script>

<template>
  <UDashboardPanel :id="`stack-new-${node}`">
    <template #header>
      <UDashboardNavbar :ui="{ title: 'gap-2.5' }">
        <template #leading><UDashboardSidebarCollapse /></template>
        <template #title>
          <!-- Phones: a back arrow instead of the full trail, so the name has room. -->
          <UButton :to="`/nodes/${node}/stacks`" icon="i-lucide-arrow-left" color="neutral" variant="ghost" size="sm" class="-ml-1.5 sm:hidden" :aria-label="t('docker.stacks.title')" />
          <NuxtLink :to="`/nodes/${node}/stacks`" class="font-normal text-muted hover:text-default max-sm:hidden">{{ t('docker.stacks.title') }}</NuxtLink>
          <UIcon name="i-lucide-chevron-right" class="size-4 text-dimmed max-sm:hidden" />
          <span>{{ t('docker.stacks.new') }}</span>
        </template>
      </UDashboardNavbar>
    </template>

    <template #body>
      <form class="mx-auto w-full max-w-7xl space-y-5" @submit.prevent="submit">
        <UFormField :label="t('docker.stacks.name')" :help="t('docker.stacks.nameHint')" required class="max-w-sm">
          <UInput v-model="name" autofocus placeholder="media" class="w-full font-mono" @update:model-value="(v: string) => (name = String(v).toLowerCase())" />
        </UFormField>
        <StackEditor v-model:compose="compose" v-model:env="env" />
        <UAlert v-if="error" color="error" variant="subtle" icon="i-lucide-circle-alert" :description="error" class="whitespace-pre-wrap" />
        <div class="flex flex-wrap items-center gap-4">
          <UButton type="submit" icon="i-lucide-rocket" :label="t('docker.stacks.createBtn')" :loading="busy" :disabled="!nameOk || !compose.trim()" />
          <UCheckbox v-model="deploy" :label="t('docker.stacks.deployNow')" />
        </div>
      </form>
      <JobModal v-model:open="runner.open.value" :node="node" :job="runner.job.value" @finished="runner.finished" />
    </template>
  </UDashboardPanel>
</template>
