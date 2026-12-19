<script setup lang="ts">
import { otherHubMonitor } from '~/utils/hubHeartbeat'

/** Add or edit a monitor, with a "Test" button that runs the check once without saving. */
const props = defineProps<{ monitor?: Monitor | null; notifiers: Notifier[] }>()
const emit = defineEmits<{ saved: [Monitor]; cancel: [] }>()
const { t } = useI18n()
const toast = useToast()
const { nodes } = useNodes()

function blank(): MonitorConfig {
  return {
    name: '',
    type: 'http',
    interval: 60,
    timeout: 10,
    retries: 1,
    notifiers: props.notifiers.filter((n) => n.default_on).map((n) => n.id!),
    url: 'https://',
    method: 'GET',
    keyword: '',
    invert_keyword: false,
    accepted_status: '200-299',
    ignore_tls: false,
    cert_expiry_days: 14,
    host: '',
    port: 443,
    record_type: 'A',
    server: '',
    expect: '',
    node: 'local',
    container: '',
  }
}
const form = reactive<MonitorConfig>({ ...blank(), ...(props.monitor ?? {}) })

const types = computed(() =>
  (['http', 'tcp', 'ping', 'dns', 'docker'] as const).map((v) => ({ value: v, label: t(`uptime.types.${v}`), icon: typeIcon(v) })),
)
const methods = ['GET', 'HEAD', 'POST', 'PUT', 'PATCH', 'DELETE', 'OPTIONS']
const records = ['A', 'AAAA', 'CNAME', 'MX', 'TXT', 'NS', 'SRV', 'CAA', 'PTR', 'SOA']
const nodeItems = computed(() => nodes.value.map((n) => ({ value: n.id, label: n.name })))
const notifierItems = computed(() => props.notifiers.map((n) => ({ value: n.id!, label: n.name })))

// Containers of the chosen machine, to pick from instead of typing.
const containers = ref<string[]>([])
watch(
  () => [form.type, form.node] as const,
  async ([type, node]) => {
    containers.value = []
    if (type !== 'docker' || !node) return
    try {
      const list = await api<{ name: string }[]>(nodePath(node, 'containers'))
      containers.value = list.map((c) => c.name).sort()
    } catch {
      /* typed by hand then */
    }
  },
  { immediate: true },
)

/** Only the fields of the chosen type go to the hub. */
function payload(): Record<string, unknown> {
  const common = { name: form.name, type: form.type, interval: form.interval, timeout: form.timeout, retries: form.retries, notifiers: form.notifiers, paused: form.paused ?? false }
  switch (form.type) {
    case 'http':
      return { ...common, url: form.url, method: form.method, keyword: form.keyword, invert_keyword: form.invert_keyword, accepted_status: form.accepted_status, ignore_tls: form.ignore_tls, cert_expiry_days: form.cert_expiry_days }
    case 'tcp':
      return { ...common, host: form.host, port: form.port }
    case 'ping':
      return { ...common, host: form.host }
    case 'dns':
      return { ...common, host: form.host, record_type: form.record_type, server: form.server, expect: form.expect }
    case 'docker':
      return { ...common, node: form.node, container: form.container }
  }
}

const saving = ref(false)
const testing = ref(false)
const result = ref<{ ok: boolean; ms?: number; message: string; cert_days?: number | null } | null>(null)

const presetOpen = ref(false)
const targetHub = ref('')
const preset = computed(() => otherHubMonitor(targetHub.value, import.meta.client ? window.location.hostname : ''))

function applyHubPreset() {
  const built = preset.value
  if (!built.ok) return
  Object.assign(form, built.check)
  if (!form.name.trim()) form.name = t('hub-heartbeat.monitorName', { host: built.host })
  presetOpen.value = false
  result.value = null
}


async function test() {
  testing.value = true
  result.value = null
  try {
    result.value = await api('/api/monitors/test', { method: 'POST', body: payload() })
  } catch (e) {
    result.value = { ok: false, message: apiError(e) }
  } finally {
    testing.value = false
  }
}

async function save() {
  saving.value = true
  try {
    const m = props.monitor?.id
      ? await api<Monitor>(`/api/monitors/${props.monitor.id}`, { method: 'PUT', body: payload() })
      : await api<Monitor>('/api/monitors', { method: 'POST', body: payload() })
    emit('saved', m)
  } catch (e) {
    toast.add({ title: t('uptime.form.saveFailed'), description: apiError(e), color: 'error' })
  } finally {
    saving.value = false
  }
}
</script>

<template>
  <form class="space-y-4" @submit.prevent="save">
    <div v-if="!monitor?.id" class="rounded-lg border border-default px-3 py-2">
      <UButton
        type="button" color="neutral" variant="ghost" icon="i-lucide-heart-pulse"
        :aria-expanded="presetOpen" :label="t('hub-heartbeat.title')" @click="presetOpen = !presetOpen"
      />
      <div v-if="presetOpen" class="space-y-3 px-1 pb-2 pt-1">
        <p class="text-sm text-muted">{{ t('hub-heartbeat.description') }}</p>
        <UFormField :label="t('hub-heartbeat.url')">
          <UInput v-model="targetHub" :placeholder="t('hub-heartbeat.placeholder')" class="w-full font-mono" />
        </UFormField>
        <p v-if="targetHub.trim() && !preset.ok" class="text-sm text-error" role="status">
          {{ t(`hub-heartbeat.${preset.reason}`) }}
        </p>
        <UButton type="button" variant="soft" :label="t('hub-heartbeat.apply')" :disabled="!preset.ok" @click="applyHubPreset" />
      </div>
    </div>


    <UFormField :label="t('uptime.form.type')">
      <div class="grid grid-cols-5 gap-1.5">
        <button
          v-for="ty in types"
          :key="ty.value"
          type="button"
          class="flex flex-col items-center gap-1 rounded-lg border px-1 py-2 text-xs transition-colors"
          :class="form.type === ty.value ? 'border-primary bg-primary/5 text-highlighted' : 'border-default text-muted hover:bg-elevated/50'"
          @click="form.type = ty.value; result = null"
        >
          <UIcon :name="ty.icon" class="size-4" />
          {{ ty.label }}
        </button>
      </div>
    </UFormField>

    <UFormField :label="t('common.name')" required>
      <UInput v-model="form.name" class="w-full" :placeholder="t('uptime.form.namePlaceholder')" autofocus />
    </UFormField>

    <template v-if="form.type === 'http'">
      <UFormField label="URL" required>
        <UInput v-model="form.url" class="w-full font-mono" placeholder="https://nas.local:5001" />
      </UFormField>
      <UFormField :label="t('uptime.form.keyword')" :hint="t('uptime.form.optional')" :help="t('uptime.form.keywordHelp')">
        <div class="flex gap-2">
          <UInput v-model="form.keyword" class="flex-1" />
          <UCheckbox v-if="form.keyword" v-model="form.invert_keyword" :label="t('uptime.form.invert')" class="self-center" />
        </div>
      </UFormField>
      <UCollapsible>
        <UButton variant="link" color="neutral" size="sm" class="px-0" trailing-icon="i-lucide-chevron-down" :label="t('uptime.form.advanced')" />
        <template #content>
          <div class="grid grid-cols-2 gap-3 pt-3">
            <UFormField :label="t('uptime.form.method')">
              <USelect v-model="form.method" :items="methods" class="w-full" />
            </UFormField>
            <UFormField :label="t('uptime.form.acceptedStatus')">
              <UInput v-model="form.accepted_status" class="w-full font-mono" />
            </UFormField>
            <UFormField :label="t('uptime.form.certDays')" :help="t('uptime.form.certDaysHelp')">
              <UInputNumber v-model="form.cert_expiry_days" :min="0" :max="365" class="w-full" />
            </UFormField>
            <UFormField :label="t('uptime.form.ignoreTls')" :help="t('uptime.form.ignoreTlsHelp')">
              <USwitch v-model="form.ignore_tls" />
            </UFormField>
          </div>
        </template>
      </UCollapsible>
    </template>

    <div v-else-if="form.type === 'tcp'" class="grid grid-cols-[1fr_7rem] gap-3">
      <UFormField :label="t('uptime.form.host')" required>
        <UInput v-model="form.host" class="w-full font-mono" placeholder="192.168.1.10" />
      </UFormField>
      <UFormField label="Port" required>
        <UInputNumber v-model="form.port" :min="1" :max="65535" class="w-full" />
      </UFormField>
    </div>

    <UFormField v-else-if="form.type === 'ping'" :label="t('uptime.form.host')" required>
      <UInput v-model="form.host" class="w-full font-mono" placeholder="192.168.1.1" />
    </UFormField>

    <template v-else-if="form.type === 'dns'">
      <div class="grid grid-cols-[1fr_7rem] gap-3">
        <UFormField :label="t('uptime.form.domain')" required>
          <UInput v-model="form.host" class="w-full font-mono" placeholder="example.com" />
        </UFormField>
        <UFormField :label="t('uptime.form.record')">
          <USelect v-model="form.record_type" :items="records" class="w-full" />
        </UFormField>
      </div>
      <div class="grid grid-cols-2 gap-3">
        <UFormField :label="t('uptime.form.dnsServer')" :hint="t('uptime.form.optional')" :help="t('uptime.form.dnsServerHelp')">
          <UInput v-model="form.server" class="w-full font-mono" placeholder="1.1.1.1" />
        </UFormField>
        <UFormField :label="t('uptime.form.expect')" :hint="t('uptime.form.optional')">
          <UInput v-model="form.expect" class="w-full font-mono" placeholder="203.0.113.7" />
        </UFormField>
      </div>
    </template>

    <div v-else-if="form.type === 'docker'" class="grid grid-cols-2 gap-3">
      <UFormField :label="t('uptime.form.machine')" required>
        <USelect v-model="form.node" :items="nodeItems" class="w-full" />
      </UFormField>
      <UFormField :label="t('uptime.form.container')" required>
        <UInputMenu v-if="containers.length" v-model="form.container" :items="containers" class="w-full" create-item />
        <UInput v-else v-model="form.container" class="w-full font-mono" placeholder="jellyfin" />
      </UFormField>
    </div>

    <div class="grid grid-cols-3 gap-3">
      <UFormField :label="t('uptime.form.interval')" :help="t('uptime.form.seconds')">
        <UInputNumber v-model="form.interval" :min="20" :max="86400" :step="10" class="w-full" />
      </UFormField>
      <UFormField :label="t('uptime.form.timeout')" :help="t('uptime.form.seconds')">
        <UInputNumber v-model="form.timeout" :min="1" :max="120" class="w-full" />
      </UFormField>
      <UFormField :label="t('uptime.form.retries')" :help="t('uptime.form.retriesHelp')">
        <UInputNumber v-model="form.retries" :min="0" :max="10" class="w-full" />
      </UFormField>
    </div>

    <UFormField :label="t('uptime.form.notify')">
      <USelectMenu
        v-if="notifierItems.length"
        v-model="form.notifiers"
        :items="notifierItems"
        value-key="value"
        multiple
        class="w-full"
        :placeholder="t('uptime.form.notifyNone')"
      />
      <p v-else class="text-sm text-muted">{{ t('uptime.form.noChannels') }}</p>
    </UFormField>

    <UAlert
      v-if="result"
      :color="result.ok ? 'success' : 'error'"
      variant="subtle"
      :icon="result.ok ? 'i-lucide-circle-check' : 'i-lucide-circle-x'"
      :title="result.ok ? t('uptime.form.testOk', { ms: formatMs(result.ms) }) : t('uptime.form.testFailed')"
      :description="result.message + (result.cert_days != null ? ` · ${t('uptime.certDays', { n: result.cert_days })}` : '')"
    />

    <div class="flex justify-end gap-2 pt-2">
      <UButton color="neutral" variant="outline" icon="i-lucide-play" :loading="testing" :label="t('uptime.form.test')" @click="test" />
      <span class="flex-1" />
      <UButton color="neutral" variant="ghost" :label="t('common.cancel')" @click="emit('cancel')" />
      <UButton type="submit" :loading="saving" :label="monitor?.id ? t('common.save') : t('uptime.form.add')" />
    </div>
  </form>
</template>
