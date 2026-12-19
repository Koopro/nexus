<script setup lang="ts">
import { buildVisual, newVisualService, visualLimits, type VisualService } from '~/utils/composeVisual'

defineProps<{ node: string }>()
const draft = defineModel<string>({ required: true })
const { t } = useI18n()
let id = 0
const row = (name = '') => ({ id: id++, ...newVisualService(name) })
const services = ref([row('web')])
const selected = ref(0)
const service = computed(() => services.value.find(s => s.id === selected.value) ?? services.value[0]!)
const result = computed(() => buildVisual(services.value))
const yaml = computed(() => result.value.text)
const discovery = ref(false)
const discoveryMounted = ref(false)
function showDiscovery() {
  discoveryMounted.value = true
  discovery.value = true
}
const issues = computed(() => result.value.issues.filter(issue => services.value[issue.row]?.id === selected.value))
watch(yaml, text => { draft.value = text }, { immediate: true })

function add() {
  if (services.value.length >= visualLimits.services) return
  const next = row()
  services.value.push(next)
  selected.value = next.id
}
function remove() {
  if (services.value.length < 2) return
  services.value = services.value.filter(s => s.id !== selected.value)
  selected.value = services.value[0]!.id
}
function addPort(s: VisualService) {
  if (s.ports.length < visualLimits.ports) s.ports.push({ host: '', target: '', protocol: 'tcp', all: false })
}
function addMount(s: VisualService) {
  if (s.mounts.length < visualLimits.mounts) s.mounts.push({ name: '', target: '', readonly: false })
}
</script>

<template>
  <div class="grid min-w-0 items-start gap-4 xl:grid-cols-[minmax(0,1.3fr)_minmax(0,1fr)]" data-visual-builder>
    <section class="min-w-0 space-y-4 rounded-xl border border-default bg-elevated/15 p-3 sm:p-4">
      <div class="flex flex-wrap items-start justify-between gap-2">
        <div>
          <h2 class="font-semibold">{{ t('composeBuilder.visual.services') }}</h2>
          <p class="text-sm text-muted">{{ t('composeBuilder.visual.servicesHint') }}</p>
        </div>
        <UButton type="button" icon="i-lucide-plus" variant="outline" color="neutral" size="sm" :label="t('composeBuilder.visual.addService')" :disabled="services.length >= visualLimits.services" @click="add" />
      </div>
      <div class="flex flex-wrap gap-2" :aria-label="t('composeBuilder.visual.services')">
        <UButton v-for="(s, index) in services" :key="s.id" type="button" class="max-w-full" :label="s.name.trim() || t('composeBuilder.visual.serviceIndex', { n: index + 1 })" :aria-pressed="s.id === selected" :color="s.id === selected ? 'primary' : 'neutral'" :variant="s.id === selected ? 'subtle' : 'ghost'" :ui="{ label: 'truncate' }" @click="selected = s.id" />
      </div>
      <div :key="selected" class="space-y-4 border-t border-default pt-4">
        <UFormField :label="t('composeBuilder.visual.serviceName')" required>
          <UInput v-model="service.name" class="w-full font-mono" maxlength="63" autocapitalize="off" spellcheck="false" placeholder="web" />
        </UFormField>
        <UFormField :label="t('composeBuilder.visual.image')" required>
          <div class="flex flex-wrap gap-2">
            <UInput v-model="service.image" class="min-w-0 flex-1 font-mono" maxlength="255" autocapitalize="off" spellcheck="false" placeholder="nginx:stable-alpine" />
            <UButton type="button" icon="i-lucide-search" color="neutral" variant="outline" :label="t('composeBuilder.discovery.open')" @click="showDiscovery" />
          </div>
        </UFormField>
        <UFormField :label="t('composeBuilder.visual.networks')" :help="t('composeBuilder.visual.networkHint')">
          <UInput v-model="service.networks" class="w-full font-mono" autocapitalize="off" spellcheck="false" maxlength="255" placeholder="app" />
        </UFormField>

        <div class="space-y-2 border-t border-default pt-3">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <div>
              <p class="text-sm font-medium">{{ t('composeBuilder.visual.ports') }}</p>
              <p class="text-xs text-muted">{{ t('composeBuilder.visual.portsHint') }}</p>
            </div>
            <UButton type="button" size="xs" variant="soft" color="neutral" icon="i-lucide-plus" :label="t('composeBuilder.visual.addPort')" :disabled="service.ports.length >= visualLimits.ports" @click="addPort(service)" />
          </div>
          <div v-for="(port, i) in service.ports" :key="i" class="space-y-2 rounded-lg border border-default p-3">
            <div class="grid grid-cols-2 gap-2 md:grid-cols-[1fr_1fr_auto_auto] md:items-end">
              <UFormField :label="t('composeBuilder.visual.hostPort')"><UInput v-model="port.host" inputmode="numeric" class="w-full font-mono" maxlength="5" placeholder="8080" /></UFormField>
              <UFormField :label="t('composeBuilder.visual.targetPort')"><UInput v-model="port.target" inputmode="numeric" class="w-full font-mono" maxlength="5" placeholder="80" /></UFormField>
              <UFormField :label="t('composeBuilder.visual.protocol')"><USelect v-model="port.protocol" :items="['tcp', 'udp']" class="w-full font-mono" /></UFormField>
              <UButton type="button" class="justify-self-end self-end" icon="i-lucide-trash-2" color="neutral" variant="ghost" :aria-label="t('composeBuilder.visual.removePort')" @click="service.ports.splice(i, 1)" />
            </div>
            <UCheckbox v-model="port.all" :label="t('composeBuilder.visual.allInterfaces')" />
          </div>
        </div>

        <div class="space-y-2 border-t border-default pt-3">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <div>
              <p class="text-sm font-medium">{{ t('composeBuilder.visual.volumes') }}</p>
              <p class="text-xs text-muted">{{ t('composeBuilder.visual.volumesHint') }}</p>
            </div>
            <UButton type="button" size="xs" variant="soft" color="neutral" icon="i-lucide-plus" :label="t('composeBuilder.visual.addVolume')" :disabled="service.mounts.length >= visualLimits.mounts" @click="addMount(service)" />
          </div>
          <div v-for="(mount, i) in service.mounts" :key="i" class="space-y-2 rounded-lg border border-default p-3">
            <div class="grid gap-2 sm:grid-cols-[1fr_1fr_auto] sm:items-end">
              <UFormField :label="t('composeBuilder.visual.volumeName')"><UInput v-model="mount.name" class="w-full font-mono" maxlength="63" autocapitalize="off" placeholder="cache" /></UFormField>
              <UFormField :label="t('composeBuilder.visual.volumeTarget')"><UInput v-model="mount.target" class="w-full font-mono" maxlength="255" autocapitalize="off" placeholder="/data" /></UFormField>
              <UButton type="button" class="justify-self-end" icon="i-lucide-trash-2" color="neutral" variant="ghost" :aria-label="t('composeBuilder.visual.removeVolume')" @click="service.mounts.splice(i, 1)" />
            </div>
            <UCheckbox v-model="mount.readonly" :label="t('composeBuilder.visual.readonly')" />
          </div>
        </div>
        <UFormField :label="t('composeBuilder.visual.environ')" :help="t('composeBuilder.visual.environHint')" class="border-t border-default pt-3">
          <UTextarea v-model="service.env" maxlength="4096" :rows="2" class="w-full font-mono text-xs" spellcheck="false" autocapitalize="off" autocomplete="off" placeholder="TZ=Europe/Vienna" />
        </UFormField>
        <p v-for="issue in issues" :key="issue.field" class="text-xs text-warning">{{ t(`composeBuilder.issue.${issue.field}`) }}</p>
        <UButton v-if="services.length > 1" type="button" icon="i-lucide-trash-2" color="neutral" variant="ghost" size="xs" :label="t('composeBuilder.visual.removeService')" @click="remove" />
      </div>
    </section>

    <section class="min-w-0 space-y-3 rounded-xl border border-default bg-elevated/15 p-3 sm:p-4">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <h2 class="font-semibold">{{ t('composeBuilder.visual.preview') }}</h2>
        <UBadge color="neutral" variant="subtle" label="compose.yaml" />
      </div>
      <p class="text-sm text-muted">{{ t('composeBuilder.visual.previewHint') }}</p>
      <UTextarea v-if="yaml" :model-value="yaml" readonly :rows="18" :aria-label="t('composeBuilder.visual.preview')" class="w-full" :ui="{ base: 'font-mono text-xs leading-relaxed' }" />
      <p v-else class="rounded-md border border-dashed border-default p-4 text-sm text-muted">{{ t('composeBuilder.visual.awaiting') }}</p>
    </section>
    <LazyHubImagePicker v-if="discoveryMounted" v-model:open="discovery" :node="node" @choose="v => service.image = v" />
  </div>
</template>
