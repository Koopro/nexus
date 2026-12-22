<script setup lang="ts">
import type { Job } from '~/composables/docker'
import type { Container } from '~/composables/types'
import type { CatalogApp } from '~/utils/appCatalog'

/** Installs one app: a question or two, then progress in plain words, then "Open". */
const props = defineProps<{ app: CatalogApp | null; node: string; host: string; memory: number }>()
const emit = defineEmits<{ close: []; changed: [] }>()
const { t, locale } = useI18n()
const { status } = useSetup()

const open = computed({ get: () => !!props.app, set: (v) => !v && emit('close') })
const step = ref<'ask' | 'working' | 'done' | 'failed'>('ask')
const form = reactive({ folder: '', user: 'admin', password: '', eula: false })
const job = ref<string | null>(null)
const details = ref(false)
const error = ref('')
const url = ref('')
const answering = ref(false)
const slow = ref(false)
const bind = ref<string | null>(null)
const busy = ref(false)

watch(
  () => props.app,
  (a) => {
    if (!a) return
    Object.assign(form, { folder: a.folder ?? '', user: 'admin', password: newAppPassword(), eula: false })
    step.value = 'ask'
    job.value = null
    details.value = false
    error.value = ''
  },
)

const asks = (f: 'folder' | 'login' | 'eula') => !!props.app?.fields.includes(f)
const ready = computed(
  () =>
    (!asks('folder') || validFolder(form.folder.trim())) &&
    (!asks('login') || (validAppUser(form.user) && validAppPassword(form.password))) &&
    (!asks('eula') || form.eula),
)
const lowMemory = computed(() => !!props.app?.ram && props.memory > 0 && props.memory < props.app.ram * 0.9 * 1024 ** 3)

async function install() {
  const app = props.app
  if (!app || !ready.value || busy.value) return
  busy.value = true
  error.value = ''
  try {
    const net = await api<{ port: number; addresses: string[]; bind: string | null; open: boolean }>(nodePath(props.node, `apps/port?want=${app.port}`))
    // On a rented server: only for the owner's devices, never for the whole internet.
    if (net.open || (net.bind && app.fixedPort)) {
      error.value = t(net.open ? 'apps.openServer' : 'apps.homeOnly', { app: app.name })
      return
    }
    if (app.fixedPort && net.port !== app.port) {
      error.value = t('apps.fixedPortTaken', { app: app.name, port: app.port })
      return
    }
    const hosts = [...new Set([props.host, ...net.addresses, ...(props.node === 'local' && status.value?.local_name ? [status.value.local_name] : [])])]
    const { compose, env } = appStack(
      app,
      {
        port: net.bind ? `${net.bind}:${net.port}` : net.port,
        folder: form.folder.trim().replace(/\/+$/, ''),
        user: form.user,
        timezone: Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC',
        german: locale.value === 'de',
        hosts,
      },
      form.password,
    )
    const res = await api<{ job: string }>(nodePath(props.node, 'stacks'), { method: 'POST', body: { name: app.id, compose, env, deploy: true } })
    url.value = `${app.noWeb ? '' : 'http://'}${net.bind ?? props.host}:${net.port}`
    bind.value = net.bind
    job.value = res.job
    step.value = 'working'
    emit('changed')
  } catch (e) {
    error.value = apiError(e)
  } finally {
    busy.value = false
  }
}

function finished(j: Job) {
  emit('changed')
  if (j.state === 'ok') {
    step.value = 'done'
    waitForAnswer()
  } else {
    error.value = j.error ?? ''
    step.value = 'failed'
  }
}

// Started is not the same as ready: many apps need a minute before their page opens.
let timer: ReturnType<typeof setTimeout> | undefined
async function waitForAnswer(tries = 0) {
  clearTimeout(timer)
  if (!tries) answering.value = slow.value = false
  const app = props.app
  if (!app || step.value !== 'done') return
  let up = false
  try {
    if (app.noWeb) {
      // Nothing to open: Docker's own health check knows.
      const all = await api<Container[]>(nodePath(props.node, 'containers'))
      up = all.some((c) => c.compose_project === app.id && c.status.includes('(healthy)'))
    } else {
      // The hub asks itself by loopback: it may not know its own .local name.
      const ask = props.node === 'local' ? url.value.replace(/^http:\/\/.*:/, `http://${bind.value ?? '127.0.0.1'}:`) : url.value
      up = (await api<{ up: boolean }[]>('/api/dashboard/ping', { method: 'POST', body: { urls: [ask] } }))[0]?.up ?? false
    }
  } catch {
    // Asked again below.
  }
  // Closed, or another app was picked, while waiting for the answer.
  if (props.app !== app || step.value !== 'done') return
  answering.value = up
  if (up) return
  slow.value = tries > 60
  timer = setTimeout(() => waitForAnswer(tries + 1), 3000)
}
onBeforeUnmount(() => clearTimeout(timer))
</script>

<template>
  <UModal v-model:open="open" :title="app ? t('apps.installTitle', { app: app.name }) : ''" :description="app ? t(`apps.catalog.${app.id}.text`) : undefined">
    <template v-if="app" #body>
      <form v-if="step === 'ask'" id="app-install" class="space-y-5" @submit.prevent="install">
        <UFormField v-if="asks('folder')" :label="t(`apps.catalog.${app.id}.folder`)" :help="t('apps.folder.help')" :error="form.folder && !validFolder(form.folder.trim()) ? t('apps.folder.bad') : undefined">
          <FolderPicker v-model="form.folder" :node="node" />
        </UFormField>
        <template v-if="asks('login')">
          <UFormField :label="t('apps.login.user')" :error="validAppUser(form.user) ? undefined : t('apps.login.badUser')">
            <UInput v-model="form.user" autocapitalize="none" autocomplete="off" spellcheck="false" class="w-full" />
          </UFormField>
          <UFormField :label="t('apps.login.password')" :help="t('apps.login.help')" :error="validAppPassword(form.password) ? undefined : t('apps.login.badPassword')">
            <UInput v-model="form.password" autocomplete="off" spellcheck="false" class="w-full font-mono" />
          </UFormField>
        </template>
        <UCheckbox v-if="asks('eula')" v-model="form.eula">
          <template #label>
            <i18n-t keypath="apps.eula" tag="span">
              <template #link><a href="https://www.minecraft.net/eula" target="_blank" rel="noopener noreferrer" class="text-primary underline">{{ t('apps.eulaLink') }}</a></template>
            </i18n-t>
          </template>
        </UCheckbox>
        <p v-if="!app.fields.length" class="text-muted">{{ t('apps.nothingToAsk') }}</p>
        <UAlert v-if="lowMemory" color="warning" variant="subtle" icon="i-lucide-memory-stick" :title="t('apps.lowMemory', { app: app.name, need: app.ram, have: formatBytes(memory) })" />
        <UAlert v-if="error" color="error" variant="subtle" icon="i-lucide-circle-alert" :title="error" />
      </form>

      <template v-else>
        <div class="flex items-start gap-3" role="status">
          <UIcon
            :name="step === 'failed' ? 'i-lucide-circle-x' : step === 'done' && answering ? 'i-lucide-circle-check' : 'i-lucide-loader-circle'"
            class="mt-0.5 size-5 shrink-0"
            :class="step === 'failed' ? 'text-error' : step === 'done' && answering ? 'text-primary' : 'animate-spin text-muted'"
          />
          <div class="min-w-0">
            <p class="font-medium">
              {{ step === 'failed' ? t('apps.failed') : step === 'working' ? t('apps.downloading') : answering ? t('apps.ready', { app: app.name }) : t('apps.starting', { app: app.name }) }}
            </p>
            <p class="mt-1 text-sm text-muted">
              {{ step === 'failed' ? t(`apps.problem.${installProblem(error)}`) : step === 'working' ? t('apps.downloadingHint') : slow && !answering ? t('apps.slow') : t(`apps.catalog.${app.id}.next`) }}
            </p>
          </div>
        </div>
        <dl v-if="step === 'done' && (asks('login') || app.noWeb)" class="mt-4 space-y-2 rounded-lg bg-elevated/60 p-4 text-sm">
          <div v-if="app.noWeb"><dt class="text-muted">{{ t('apps.address') }}</dt><dd class="select-all font-mono">{{ url }}</dd></div>
          <template v-if="asks('login')">
            <div><dt class="text-muted">{{ t('apps.login.user') }}</dt><dd class="select-all font-mono">{{ form.user }}</dd></div>
            <div><dt class="text-muted">{{ t('apps.login.password') }}</dt><dd class="select-all font-mono">{{ form.password }}</dd></div>
          </template>
        </dl>
        <UButton class="mt-4" :label="t(details ? 'apps.hideDetails' : 'apps.showDetails')" color="neutral" variant="link" size="sm" :padded="false" @click="details = !details" />
        <JobLog v-if="job" v-show="details" class="mt-2" :node="node" :job="job" @finished="finished" />
      </template>
    </template>
    <template v-if="app" #footer>
      <div class="flex w-full justify-end gap-2">
        <UButton color="neutral" variant="ghost" :label="step === 'ask' ? t('common.cancel') : t('common.close')" @click="emit('close')" />
        <UButton v-if="step === 'ask'" type="submit" form="app-install" icon="i-lucide-download" :label="t('apps.install')" :loading="busy" :disabled="!ready" />
        <UButton v-if="step === 'done' && !app.noWeb" :to="url" target="_blank" trailing-icon="i-lucide-external-link" :label="t('apps.open')" :disabled="!answering" />
      </div>
    </template>
  </UModal>
</template>
