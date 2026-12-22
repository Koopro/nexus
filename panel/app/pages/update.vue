<script setup lang="ts">
import type { UpdateMachine, UpdateStep } from '~/composables/useNexusUpdate'

definePageMeta({ role: 'admin' })

const { t } = useI18n()
const toast = useToast()
const { state, running, refresh, check, apply, setHold } = useNexusUpdate()

const checking = ref(false)
const starting = ref(false)
const review = ref<{ ids: string[]; version: string; heldNames: string[] } | null>(null)
const holdTarget = ref<UpdateMachine | null>(null)
const holdOpen = ref(false)
const savingHold = ref(false)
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
  const request = review.value
  if (!request?.ids.length || running.value || state.value?.holds_unavailable) return
  starting.value = true
  try {
    startedOn.value = state.value?.current ?? null
    // A hold removed since opening this review must not add another target.
    // The hub independently excludes any hold added since the review.
    await apply(request.ids, request.version)
    review.value = null
  } catch (e) {
    startedOn.value = null
    if ((e as { statusCode?: number }).statusCode === 409) {
      review.value = null
      await load()
    }
    toast.add({ title: t('selfupdate.startFailed'), description: apiError(e), color: 'error' })
  } finally {
    starting.value = false
  }
}

const latest = computed(() => state.value?.latest ?? null)
const behind = (m: UpdateMachine) => versionBehind(m.version, latest.value?.version)
const held = computed(() => (state.value?.machines ?? []).filter((m) => m.on_hold))
const updatable = computed(() => (state.value?.machines ?? []).filter((m) => !m.on_hold && m.can_install && behind(m)))
const stuck = computed(() => (state.value?.machines ?? []).filter((m) => !m.on_hold && !m.can_install && behind(m)))
const fleetNeedsUpdate = computed(() => !!latest.value && (state.value?.available || state.value?.machines.some(behind)))

function openReview() {
  if (!latest.value) return
  review.value = {
    ids: updatable.value.map((m) => m.id),
    version: latest.value.version,
    heldNames: held.value.filter(behind).map((m) => m.name),
  }
}

function openHold(m: UpdateMachine) {
  holdTarget.value = m
  holdOpen.value = true
}

async function changeHold() {
  const target = holdTarget.value
  if (!target || savingHold.value || running.value || starting.value || state.value?.holds_unavailable) return
  savingHold.value = true
  try {
    await setHold(target.id, !target.on_hold)
    review.value = null
    holdOpen.value = false
  } catch (e) {
    toast.add({ title: t('selfupdate.hold.saveFailed'), description: apiError(e), color: 'error' })
  } finally {
    savingHold.value = false
  }
}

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
          <p class="text-muted">{{ t('selfupdate.intro') }}</p>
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

          <UAlert
            v-if="state.holds_unavailable"
            color="error"
            variant="subtle"
            icon="i-lucide-shield-alert"
            :title="t('selfupdate.hold.unavailable')"
            :description="t('selfupdate.hold.unavailableDetail')"
          />

          <!-- Release and rollout review. -->
          <section class="rounded-xl border border-default p-6">
            <template v-if="fleetNeedsUpdate && latest">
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
                  :aria-expanded="showNotes"
                  @click="showNotes = !showNotes"
                />
                <div v-if="showNotes" class="mt-2 max-h-96 overflow-auto rounded-lg bg-elevated/60 p-4" tabindex="0" role="region" :aria-label="t('selfupdate.whatsNew')">
                  <ReleaseNotes :text="latest.notes" />
                </div>
              </div>

              <div v-if="!running" class="mt-5 flex flex-wrap items-center gap-2">
                <template v-if="review">
                  <div class="w-full space-y-1">
                    <p class="text-sm font-medium">{{ t('selfupdate.confirm', review.ids.length) }}</p>
                    <p v-if="review.heldNames.length" class="break-words text-sm text-muted">
                      {{ t('selfupdate.hold.skippedNames', { names: review.heldNames.join(', ') }) }}
                    </p>
                  </div>
                  <UButton :loading="starting" :disabled="state.holds_unavailable" :label="t('selfupdate.updateNow')" @click="start" />
                  <UButton color="neutral" variant="ghost" :disabled="starting" :label="t('common.cancel')" @click="review = null" />
                </template>
                <template v-else>
                  <UButton
                    icon="i-lucide-download"
                    :disabled="!updatable.length || !state.verifies || state.holds_unavailable"
                    :label="updatable.length > 1 ? t('selfupdate.updateCount', { n: updatable.length }) : t('selfupdate.update')"
                    @click="openReview"
                  />
                  <UButton color="neutral" variant="link" trailing-icon="i-lucide-external-link" :label="t('selfupdate.releaseNotes')" :to="latest.url" target="_blank" rel="noopener noreferrer" />
                  <UButton color="neutral" variant="link" icon="i-lucide-refresh-cw" :loading="checking" :label="t('selfupdate.checkNow')" @click="checkNow" />
                </template>
              </div>
              <p v-if="!running && updatable.length" class="mt-2 text-xs text-muted">{{ t('selfupdate.how') }}</p>
              <p v-else-if="!running && held.some(behind)" class="mt-2 text-sm text-muted">{{ t('selfupdate.hold.notTargeted') }}</p>
            </template>

            <template v-else>
              <div class="flex items-start gap-3">
                <UIcon :name="state.building ? 'i-lucide-hourglass' : state.error ? 'i-lucide-cloud-off' : 'i-lucide-circle-check'" class="mt-0.5 size-5 shrink-0" :class="state.error || state.building ? 'text-muted' : 'text-primary'" />
                <div class="min-w-0 flex-1">
                  <h2 class="font-semibold">
                    <template v-if="state.building && latest">{{ t('selfupdate.building', { version: latest.version }) }}</template>
                    <template v-else>{{ state.error && !latest ? t('selfupdate.unknown') : t('selfupdate.current', { version: state.current }) }}</template>
                  </h2>
                  <p class="mt-0.5 text-sm text-muted">
                    <template v-if="state.building">{{ t('selfupdate.buildingHint', { version: state.current }) }}</template>
                    <template v-else-if="state.error">{{ t('selfupdate.checkError', { error: state.error }) }}</template>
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
            <p class="mt-1 text-sm text-muted">{{ t('selfupdate.hold.scope') }}</p>
            <p v-if="state.rollout?.held?.length" class="mt-1 break-words text-sm text-muted">
              {{ t('selfupdate.hold.skippedNames', { names: state.rollout.held.map(m => m.name).join(', ') }) }}
            </p>
            <ul class="mt-3 divide-y divide-default rounded-xl border border-default">
              <li v-for="m in state.machines" :key="m.id" class="flex items-center gap-3 px-4 py-3">
                <div class="min-w-0 flex-1">
                  <p class="break-words font-medium">
                    {{ m.name }}
                    <span v-if="m.local" class="ml-1 text-xs font-normal text-muted">{{ t('selfupdate.hub') }}</span>
                  </p>
                  <div v-if="m.on_hold" class="mt-1">
                    <UBadge color="warning" variant="subtle" size="sm" :label="t('selfupdate.hold.badge')" />
                    <p class="mt-1 text-xs text-muted">{{ t('selfupdate.hold.reason') }}</p>
                  </div>
                  <template v-else-if="progress(m.id)">
                    <p class="text-sm" :class="progress(m.id)!.step === 'failed' ? 'text-error' : 'text-muted'">
                      {{ t(`selfupdate.step.${progress(m.id)!.step}`) }}<template v-if="progress(m.id)!.message">: {{ progress(m.id)!.message }}</template>
                    </p>
                  </template>
                  <p v-else class="text-sm" :class="toneClass[machineNote(m).tone]">{{ machineNote(m).text }}</p>
                </div>
                <span class="font-mono text-xs text-muted tabular-nums">{{ m.version ?? '–' }}</span>
                <UIcon
                  v-if="!m.on_hold && progress(m.id)"
                  :name="stepIcon[progress(m.id)!.step]"
                  class="size-5 shrink-0"
                  :class="[
                    progress(m.id)!.step === 'done' ? 'text-primary' : progress(m.id)!.step === 'failed' ? 'text-error' : 'text-muted',
                    ['installing', 'restarting'].includes(progress(m.id)!.step) ? 'animate-spin' : '',
                  ]"
                />
                <UTooltip :text="t(m.on_hold ? 'selfupdate.hold.remove' : 'selfupdate.hold.add')">
                  <UButton
                    color="neutral"
                    variant="ghost"
                    class="size-10 shrink-0 justify-center"
                    :icon="m.on_hold ? 'i-lucide-lock-open' : 'i-lucide-lock'"
                    :aria-label="t(m.on_hold ? 'selfupdate.hold.removeFor' : 'selfupdate.hold.addFor', { machine: m.name })"
                    :disabled="running || starting || savingHold || state.holds_unavailable"
                    @click="openHold(m)"
                  />
                </UTooltip>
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

      <UModal
        v-model:open="holdOpen"
        :title="t(holdTarget?.on_hold ? 'selfupdate.hold.remove' : 'selfupdate.hold.add')"
        :description="t(holdTarget?.on_hold ? 'selfupdate.hold.removeDetail' : 'selfupdate.hold.addDetail', { machine: holdTarget?.name ?? '' })"
      >
        <template #footer>
          <div class="flex flex-wrap justify-end gap-2">
            <UButton color="neutral" variant="ghost" :disabled="savingHold" :label="t('common.cancel')" @click="holdOpen = false" />
            <UButton
              :color="holdTarget?.on_hold ? 'primary' : 'warning'"
              :loading="savingHold"
              :disabled="running || starting || state?.holds_unavailable"
              :label="t(holdTarget?.on_hold ? 'selfupdate.hold.remove' : 'selfupdate.hold.add')"
              @click="changeHold"
            />
          </div>
        </template>
      </UModal>
    </template>
  </UDashboardPanel>
</template>
