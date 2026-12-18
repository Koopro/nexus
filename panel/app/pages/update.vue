<script setup lang="ts">
import type { UpdateMachine, UpdateStep } from '~/composables/useNexusUpdate'

definePageMeta({ role: 'admin' })

const { t } = useI18n()
const toast = useToast()
const { state, running, refresh, check, apply } = useNexusUpdate()

const checking = ref(false)
const starting = ref(false)
const confirming = ref(false)
const showNotes = ref(false)
const loadError = ref<string | null>(null)

const startedOn = ref<string | null>(null)

async function load() {
  try {
    await refresh()
    loadError.value = null
  } catch (e) {
    // While the hub restarts into the new version it doesn't answer for a moment.
    if (!startedOn.value) loadError.value = apiError(e)
  }
}
onMounted(load)

// Poll fast during an update; reload the page once the hub runs the new version, so the new
// panel files are used.
let timer: ReturnType<typeof setTimeout> | undefined
async function poll() {
  await load()
  const s = state.value
  if (startedOn.value && s && s.current !== startedOn.value) {
    toast.add({ title: t('selfupdate.updatedTo', { version: s.current }), color: 'success' })
    setTimeout(() => window.location.reload(), 1200)
    return
  }
  if (running.value || startedOn.value) timer = setTimeout(poll, 2000)
}
watch(running, (r) => {
  if (r) {
    startedOn.value ??= state.value?.current ?? null
    clearTimeout(timer)
    timer = setTimeout(poll, 2000)
  }
})
onBeforeUnmount(() => clearTimeout(timer))
// A finished rollout that didn't restart the hub: stop waiting for it.
watch(
  () => state.value?.rollout,
  (r) => {
    if (!r?.finished) return
    const hub = r.nodes.find((n) => n.id === 'local')
    if (!hub || hub.step === 'failed') startedOn.value = null
  },
)

async function checkNow() {
  checking.value = true
  try {
    await check()
  } catch (e) {
    toast.add({ title: t('selfupdate.checkFailed'), description: apiError(e), color: 'error' })
  } finally {
    checking.value = false
  }
}

async function start() {
  starting.value = true
  try {
    startedOn.value = state.value?.current ?? null
    await apply()
    confirming.value = false
  } catch (e) {
    startedOn.value = null
    toast.add({ title: t('selfupdate.startFailed'), description: apiError(e), color: 'error' })
  } finally {
    starting.value = false
  }
}

const latest = computed(() => state.value?.latest ?? null)
const behind = (m: UpdateMachine) => versionBehind(m.version, latest.value?.version)
const updatable = computed(() => (state.value?.machines ?? []).filter((m) => m.can_install && behind(m)))
const stuck = computed(() => (state.value?.machines ?? []).filter((m) => !m.can_install && behind(m)))

function progress(id: string) {
  return state.value?.rollout?.nodes.find((n) => n.id === id)
}
const stepIcon: Record<UpdateStep, string> = {
  waiting: 'i-lucide-clock',
  installing: 'i-lucide-loader-circle',
  restarting: 'i-lucide-loader-circle',
  done: 'i-lucide-circle-check',
  failed: 'i-lucide-circle-x',
}

function machineNote(m: UpdateMachine): { text: string; tone: 'muted' | 'warning' | 'error' | 'ok' } {
  if (m.error) return { text: t('common.unreachable'), tone: 'error' }
  if (!latest.value || !behind(m)) return { text: t('selfupdate.upToDate'), tone: 'ok' }
  if (m.can_install) return { text: t('selfupdate.willUpdate', { version: latest.value.version }), tone: 'muted' }
  return { text: t(`selfupdate.blocker.${m.blocker ?? 'old'}`), tone: 'warning' }
}
const toneClass = { muted: 'text-muted', warning: 'text-amber-600 dark:text-amber-400', error: 'text-error', ok: 'text-muted' }

const published = computed(() => {
  const p = latest.value?.published
  return p ? new Date(p).toLocaleDateString(intlLocale(), { dateStyle: 'medium' }) : ''
})
</script>

<template>
  <UDashboardPanel id="update">
    <template #header>
      <UDashboardNavbar :title="t('selfupdate.title')">
        <template #leading><UDashboardSidebarCollapse /></template>
      </UDashboardNavbar>
    </template>
    <template #body>
      <div class="mx-auto w-full max-w-2xl space-y-6 py-2">
        <section>
          <h1 class="text-2xl font-semibold tracking-tight">{{ t('selfupdate.title') }}</h1>
          <p class="mt-1 text-muted">{{ t('selfupdate.intro') }}</p>
        </section>

        <UAlert v-if="loadError" color="error" variant="subtle" icon="i-lucide-circle-alert" :title="t('common.requestFailed')" :description="loadError" />

        <template v-if="state">
          <UAlert
            v-if="!state.verifies"
            color="warning"
            variant="subtle"
            icon="i-lucide-shield-alert"
            :title="t('selfupdate.noKeyTitle')"
            :description="t('selfupdate.noKey')"
          />

          <!-- What's there: the one thing this page is for. -->
          <section class="rounded-xl border border-default p-6">
            <template v-if="state.available && latest">
              <div class="flex items-start gap-3">
                <UIcon name="i-lucide-sparkles" class="mt-0.5 size-5 shrink-0 text-primary" />
                <div class="min-w-0 flex-1">
                  <h2 class="font-semibold">{{ t('selfupdate.available', { version: latest.version }) }}</h2>
                  <p class="mt-0.5 text-sm text-muted">
                    {{ t('selfupdate.youHave', { version: state.current }) }}<template v-if="published"> · {{ t('selfupdate.released', { date: published }) }}</template>
                  </p>
                </div>
              </div>

              <div v-if="latest.notes" class="mt-4">
                <UButton
                  size="sm"
                  color="neutral"
                  variant="link"
                  class="px-0"
                  :icon="showNotes ? 'i-lucide-chevron-down' : 'i-lucide-chevron-right'"
                  :label="t('selfupdate.whatsNew')"
                  @click="showNotes = !showNotes"
                />
                <pre v-if="showNotes" class="mt-2 max-h-72 overflow-auto whitespace-pre-wrap rounded-lg bg-elevated/60 p-3 font-sans text-sm">{{ latest.notes }}</pre>
              </div>

              <div v-if="!running" class="mt-5 flex flex-wrap items-center gap-2">
                <template v-if="confirming">
                  <span class="text-sm">{{ t('selfupdate.confirm', updatable.length) }}</span>
                  <UButton :loading="starting" :label="t('selfupdate.updateNow')" @click="start" />
                  <UButton color="neutral" variant="ghost" :label="t('common.cancel')" @click="confirming = false" />
                </template>
                <template v-else>
                  <UButton
                    icon="i-lucide-download"
                    :disabled="!updatable.length || !state.verifies"
                    :label="updatable.length > 1 ? t('selfupdate.updateAll', { n: updatable.length }) : t('selfupdate.update')"
                    @click="confirming = true"
                  />
                  <UButton color="neutral" variant="link" trailing-icon="i-lucide-external-link" :label="t('selfupdate.releaseNotes')" :to="latest.url" target="_blank" rel="noopener noreferrer" />
                </template>
              </div>
              <p v-if="!running && updatable.length" class="mt-2 text-xs text-muted">{{ t('selfupdate.how') }}</p>
            </template>

            <template v-else>
              <div class="flex items-start gap-3">
                <UIcon :name="state.error ? 'i-lucide-cloud-off' : 'i-lucide-circle-check'" class="mt-0.5 size-5 shrink-0" :class="state.error ? 'text-muted' : 'text-primary'" />
                <div class="min-w-0 flex-1">
                  <h2 class="font-semibold">{{ state.error && !latest ? t('selfupdate.unknown') : t('selfupdate.current', { version: state.current }) }}</h2>
                  <p class="mt-0.5 text-sm text-muted">
                    <template v-if="state.error">{{ t('selfupdate.checkError', { error: state.error }) }}</template>
                    <template v-else-if="state.checked">{{ t('selfupdate.checked', { time: formatWhen(state.checked) }) }}</template>
                    <template v-else>{{ t('selfupdate.notChecked') }}</template>
                  </p>
                </div>
                <UButton size="sm" color="neutral" variant="outline" icon="i-lucide-refresh-cw" :loading="checking" :label="t('selfupdate.checkNow')" @click="checkNow" />
              </div>
              <p v-if="!state.auto_check" class="mt-3 text-xs text-muted">{{ t('selfupdate.autoOff') }}</p>
            </template>
          </section>

          <section>
            <h2 class="font-semibold">{{ t('nav.machines') }}</h2>
            <ul class="mt-3 divide-y divide-default rounded-xl border border-default">
              <li v-for="m in state.machines" :key="m.id" class="flex items-center gap-3 px-4 py-3">
                <div class="min-w-0 flex-1">
                  <p class="font-medium">
                    {{ m.name }}
                    <span v-if="m.local" class="ml-1 text-xs font-normal text-muted">{{ t('selfupdate.hub') }}</span>
                  </p>
                  <template v-if="progress(m.id)">
                    <p class="text-sm" :class="progress(m.id)!.step === 'failed' ? 'text-error' : 'text-muted'">
                      {{ t(`selfupdate.step.${progress(m.id)!.step}`) }}<template v-if="progress(m.id)!.message">: {{ progress(m.id)!.message }}</template>
                    </p>
                  </template>
                  <p v-else class="text-sm" :class="toneClass[machineNote(m).tone]">{{ machineNote(m).text }}</p>
                </div>
                <span class="font-mono text-xs text-muted tabular-nums">{{ m.version ?? '–' }}</span>
                <UIcon
                  v-if="progress(m.id)"
                  :name="stepIcon[progress(m.id)!.step]"
                  class="size-5 shrink-0"
                  :class="[
                    progress(m.id)!.step === 'done' ? 'text-primary' : progress(m.id)!.step === 'failed' ? 'text-error' : 'text-muted',
                    ['installing', 'restarting'].includes(progress(m.id)!.step) ? 'animate-spin' : '',
                  ]"
                />
              </li>
            </ul>
            <p v-if="stuck.length && !running" class="mt-2 text-xs text-muted">{{ t('selfupdate.stuckHint') }}</p>
          </section>
        </template>
        <div v-else-if="!loadError" class="space-y-3">
          <USkeleton class="h-32 w-full rounded-xl" />
          <USkeleton class="h-40 w-full rounded-xl" />
        </div>
      </div>
    </template>
  </UDashboardPanel>
</template>
