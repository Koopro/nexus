<script setup lang="ts">
import type { DropdownMenuItem } from '@nuxt/ui'
import type { UpdateScope } from '~/utils/updatePreflight'
import type { GitCompose, GitSource, StackDetail } from '~/composables/docker'
import { readVisual } from '~/utils/composeVisual'

const route = useRoute()
const node = computed(() => String(route.params.node))
const name = computed(() => String(route.params.name))
const { t } = useI18n()
const toast = useToast()
const canManage = useCanManage(node)
const { can } = useMe()
const updateScope = shallowRef<UpdateScope | null>(null)
const canUpdate = computed(() => canManage.value && can('operator') && stack.value?.managed === true)
function updateStack() {
  const scope = updateScope.value
  updateScope.value = null
  if (canUpdate.value && scope?.kind === 'stack' && scope.name === name.value) act('update')
}

const stack = ref<StackDetail | null>(null)
const loadError = ref<string | null>(null)
const compose = ref('')
const env = ref('')
const saved = ref({ compose: '', env: '' })
const dirty = computed(() => compose.value !== saved.value.compose || env.value !== saved.value.env)
const runner = useJobRunner(node)
const saving = ref(false)
const saveError = ref<string | null>(null)

async function load(resetText = false) {
  try {
    const s = await api<StackDetail>(nodePath(node.value, `stacks/${name.value}`))
    stack.value = s
    loadError.value = null
    if (resetText || !dirty.value) {
      compose.value = s.compose ?? ''
      env.value = s.env ?? ''
      saved.value = { compose: compose.value, env: env.value }
    }
    if (s.job && !runner.open.value) runner.watchJob(s.job, () => load())
  } catch (e) {
    loadError.value = apiError(e)
  }
}
let timer: ReturnType<typeof setInterval> | undefined
onMounted(() => {
  load(true)
  timer = setInterval(() => document.visibilityState === 'visible' && load(), 5000)
})
onBeforeUnmount(() => clearInterval(timer))

const managed = computed(() => stack.value?.managed ?? false)
const readable = computed(() => stack.value?.compose != null)
const running = computed(() => stack.value?.containers.filter((c) => c.state === 'running').length ?? 0)

// Git: a newer file goes into the editor, from there it takes the same way as any other edit.
const gitOpen = ref(false)
const gitBusy = ref(false)
const gitNext = ref<GitSource | null>(null)
const gitNote = ref<{ relative: boolean; env: boolean } | null>(null)
function fromGit(file: GitCompose, source: GitSource) {
  gitOpen.value = false
  if (stack.value?.git && !file.changed && file.compose.trimEnd() === saved.value.compose.trimEnd()) {
    toast.add({ title: t('git.same'), description: t('git.sameText', { commit: file.commit.slice(0, 7) }), color: 'success', icon: 'i-lucide-circle-check' })
    return
  }
  gitNext.value = source
  gitNote.value = { relative: file.relative, env: !!file.env && file.env.trim() !== saved.value.env.trim() }
  compose.value = file.compose
  // An .env in the repository is often only an example; what runs here stays.
  if (!saved.value.env.trim()) env.value = file.env
}
async function checkGit() {
  const s = stack.value?.git
  if (!s || gitBusy.value) return
  if (dirty.value) return void toast.add({ title: t('git.unsaved'), color: 'warning' })
  gitBusy.value = true
  try {
    const file = await api<GitCompose>(nodePath(node.value, 'git/compose'), { method: 'POST', body: { stack: name.value } })
    fromGit(file, { url: s.url, branch: s.branch, path: s.path || file.path, token: s.token, commit: file.commit, hash: file.hash })
  } catch (e) {
    toast.add({ title: t('git.failed'), description: apiError(e), color: 'error' })
  } finally {
    gitBusy.value = false
  }
}
async function gitDetach() {
  try {
    await api(nodePath(node.value, `stacks/${name.value}`), { method: 'PUT', body: { compose: saved.value.compose, env: saved.value.env, deploy: false, git_off: true } })
    gitOpen.value = false
    await load()
  } catch (e) {
    toast.add({ title: t('common.requestFailed'), description: apiError(e), color: 'error' })
  }
}
watch(dirty, (d) => {
  if (!d) gitNext.value = gitNote.value = null
})

async function save(deploy: boolean) {
  if (saving.value) return
  saving.value = true
  saveError.value = null
  try {
    const res = await api<{ job: string | null }>(nodePath(node.value, `stacks/${name.value}`), {
      method: 'PUT',
      body: { compose: compose.value, env: env.value, deploy, git: gitNext.value ?? undefined },
    })
    saved.value = { compose: compose.value, env: env.value }
    if (res.job) runner.watchJob(res.job, () => load())
    else toast.add({ title: t('docker.stacks.saved'), color: 'success', icon: 'i-lucide-circle-check', duration: 2000 })
    await load()
  } catch (e) {
    saveError.value = apiError(e)
  } finally {
    saving.value = false
  }
}

function act(action: string, pull = false) {
  runner.start(`stacks/${name.value}/${action}`, { pull }, () => load())
}

// Compare only the supported Compose form. The running project may differ; raw YAML keeps
// the existing path and is explicitly not evaluated in the optional review.
const liveOpen = ref(false)
const liveEligible = computed(() => managed.value && !stack.value?.adopted_from && !stack.value?.project_dir)

const stackLogsOpen = ref(false)

const reviewOpen = ref(false)
const reviewIntent = ref<'inspect' | 'apply' | 'saveApply'>('inspect')
const proposal = ref({ compose: '', env: '' })
const reviewBase = ref({ compose: '', env: '' })
const reviewBefore = ref<{ compose: string; env: string } | null>(null)
const known = computed(() => readVisual(compose.value, env.value) !== null)
const knownBefore = computed(() => readVisual(saved.value.compose, saved.value.env) !== null)
function review(intent: 'inspect' | 'apply' | 'saveApply') {
  reviewIntent.value = intent
  proposal.value = { compose: compose.value, env: env.value }
  reviewBase.value = { ...saved.value }
  reviewBefore.value = intent !== 'apply' && dirty.value && managed.value ? { ...saved.value } : null
  reviewOpen.value = true
}
function deploySaved() {
  if (!canManage.value || !managed.value || dirty.value) return
  if (known.value) review('apply')
  else act('deploy')
}
function deployEdits() {
  if (!canManage.value || !compose.value.trim()) return
  if (known.value && dirty.value && knownBefore.value) review('saveApply')
  else save(true)
}
function reviewed() {
  if (!canManage.value || !known.value) return
  if (compose.value !== proposal.value.compose || env.value !== proposal.value.env
    || saved.value.compose !== reviewBase.value.compose || saved.value.env !== reviewBase.value.env) {
    toast.add({ title: t('composeBuilder.review.stale'), color: 'warning' })
    return
  }
  if (reviewIntent.value === 'apply' && !dirty.value) act('deploy')
  if (reviewIntent.value === 'saveApply' && dirty.value && knownBefore.value) save(true)
}

const adopting = ref(false)
async function adopt() {
  adopting.value = true
  try {
    const res = await api<{ project_dir: string | null }>(nodePath(node.value, `stacks/${name.value}/adopt`), { method: 'POST', body: {} })
    toast.add({
      title: t('docker.stacks.adopted', { name: name.value }),
      description: res.project_dir ? t('docker.stacks.adoptedRelative', { dir: res.project_dir }) : undefined,
      color: 'success',
      icon: 'i-lucide-circle-check',
    })
    await load(true)
  } catch (e) {
    toast.add({ title: t('docker.job.failed'), description: apiError(e), color: 'error' })
  } finally {
    adopting.value = false
  }
}

const removeOpen = ref(false)
const removeVolumes = ref(false)
function remove() {
  removeOpen.value = false
  runner.start(`stacks/${name.value}?volumes=${removeVolumes.value}`, {}, (j) => {
    if (j.state === 'ok') navigateTo(`/nodes/${node.value}/stacks`)
  }, 'DELETE')
}

const menu = computed<DropdownMenuItem[][]>(() => [
  [
    { label: t('docker.stacks.update'), icon: 'i-lucide-download', disabled: !canUpdate.value, onSelect: () => { updateScope.value = { kind: 'stack', name: name.value } } },
    { label: t('docker.stacks.restart'), icon: 'i-lucide-rotate-cw', disabled: !stack.value?.containers.length, onSelect: () => act('restart') },
    running.value
      ? { label: t('docker.stacks.stop'), icon: 'i-lucide-square', onSelect: () => act('stop') }
      : { label: t('docker.stacks.start'), icon: 'i-lucide-play', disabled: !stack.value?.containers.length, onSelect: () => act('start') },
    { label: t('docker.stacks.down'), icon: 'i-lucide-arrow-down-to-line', disabled: !stack.value?.containers.length, onSelect: () => act('down') },
  ],
  [{ label: t('docker.stacks.remove'), icon: 'i-lucide-trash-2', color: 'error', disabled: !managed.value, onSelect: () => (removeOpen.value = true) }],
])

function dot(state: string) {
  return state === 'running' ? 'ok' : state === 'exited' || state === 'dead' ? 'idle' : 'warning'
}
</script>

<template>
  <UDashboardPanel :id="`stack-${node}-${name}`">
    <template #header>
      <UDashboardNavbar :ui="{ title: 'gap-2.5' }">
        <template #leading><UDashboardSidebarCollapse /></template>
        <template #title>
          <!-- Phones: a back arrow instead of the full trail, so the name has room. -->
          <UButton :to="`/nodes/${node}/stacks`" icon="i-lucide-arrow-left" color="neutral" variant="ghost" size="sm" class="-ml-1.5 sm:hidden" :aria-label="t('docker.stacks.title')" />
          <NuxtLink :to="`/nodes/${node}/stacks`" class="font-normal text-muted hover:text-default max-sm:hidden">{{ t('docker.stacks.title') }}</NuxtLink>
          <UIcon name="i-lucide-chevron-right" class="size-4 text-dimmed max-sm:hidden" />
          <span class="truncate">{{ name }}</span>
          <UBadge v-if="stack && !managed" :color="stack.origin === 'portainer' ? 'warning' : 'neutral'" variant="subtle" size="sm" :label="t(`docker.stacks.origin.${stack.origin ?? 'external'}`)" />
        </template>
        <template #right>
          <template v-if="stack && canManage">
            <UButton v-if="managed" icon="i-lucide-rocket" :label="t('docker.stacks.deploy')" :disabled="dirty" @click="deploySaved" />
            <UDropdownMenu :items="menu" :content="{ align: 'end' }">
              <UButton icon="i-lucide-ellipsis" color="neutral" variant="outline" :aria-label="t('docker.containers.more')" />
            </UDropdownMenu>
          </template>
        </template>
      </UDashboardNavbar>
    </template>

    <template #body>
      <div class="mx-auto w-full max-w-7xl space-y-6">
        <UAlert v-if="loadError" color="error" variant="subtle" icon="i-lucide-circle-alert" :title="loadError" />
        <div v-else-if="!stack" class="space-y-3">
          <USkeleton class="h-10 w-64" />
          <USkeleton class="h-80 rounded-xl" />
        </div>

        <template v-else>
          <UAlert v-if="!canManage" color="neutral" variant="subtle" icon="i-lucide-lock" :title="t('docker.manageOff')" />

          <UAlert
            v-if="!managed && canManage"
            :color="stack.origin === 'portainer' ? 'warning' : 'info'"
            variant="subtle"
            icon="i-lucide-hand-helping"
            :title="t('docker.stacks.externalTitle')"
            :description="readable ? t(stack.origin === 'portainer' ? 'docker.stacks.externalPortainer' : 'docker.stacks.externalOther') : t('docker.stacks.noFile', { file: stack.config_files ?? '?' })"
            :actions="readable ? [{ label: t('docker.stacks.adopt'), icon: 'i-lucide-download', loading: adopting, onClick: adopt }] : undefined"
          />

          <section>
            <div class="mb-2 flex flex-wrap items-center justify-between gap-2">
              <h2 class="text-sm font-medium text-muted">{{ t('docker.stacks.containers') }}</h2>
              <div class="flex flex-wrap gap-2">
                <UButton v-if="managed" icon="i-lucide-git-compare-arrows" color="neutral" variant="outline" size="sm" :label="t('composeLive.open')" @click="liveOpen = true" />
                <UButton icon="i-lucide-logs" color="neutral" variant="outline" size="sm" :label="t('stackLogs.open')" @click="stackLogsOpen = true" />
              </div>
            </div>
            <p v-if="!stack.containers.length" class="rounded-xl border border-dashed border-default px-4 py-6 text-center text-sm text-muted">{{ t('docker.stacks.noContainers') }}</p>
            <ul v-else class="divide-y divide-default overflow-hidden rounded-xl border border-default">
              <li v-for="c in stack.containers" :key="c.id">
                <NuxtLink :to="`/nodes/${node}/containers/${c.id}`" class="group flex items-center gap-4 px-4 py-2.5 transition hover:bg-elevated/30">
                  <StatusDot :status="dot(c.state)" :label="dockerState(c.state)" />
                  <span class="min-w-0 flex-1 truncate">
                    <span class="font-medium group-hover:text-primary">{{ c.service || c.name }}</span>
                    <span class="text-sm text-muted"> · {{ dockerStatus(c.status) }}</span>
                  </span>
                  <span class="hidden truncate font-mono text-xs text-dimmed md:inline">{{ c.image }}</span>
                </NuxtLink>
              </li>
            </ul>
          </section>

          <section class="space-y-3">
            <div class="flex flex-wrap items-center gap-x-3 gap-y-1">
              <h2 class="text-sm font-medium text-muted">{{ t('docker.stacks.editor') }}</h2>
              <UBadge v-if="dirty" color="warning" variant="subtle" size="sm" :label="t('docker.stacks.unsaved')" />
              <span v-if="stack.deployed" class="text-xs text-dimmed">{{ t('docker.stacks.lastDeploy', { time: relativeTime(stack.deployed * 1000) }) }}</span>
              <span v-if="stack.project_dir" class="text-xs text-dimmed">{{ t('docker.stacks.projectDir', { dir: stack.project_dir }) }}</span>
              <span v-if="!managed && readable" class="text-xs text-dimmed">{{ t('docker.stacks.readOnly') }}</span>
            </div>
            <div v-if="managed && canManage" class="flex flex-wrap items-center gap-x-3 gap-y-2 text-sm">
              <template v-if="stack.git">
                <span class="flex min-w-0 items-center gap-1.5 text-muted">
                  <UIcon name="i-lucide-git-branch" class="size-4 shrink-0" />
                  <span class="min-w-0 break-all">{{ stack.git.url.replace('https://', '') }} · {{ stack.git.path }}<template v-if="stack.git.commit"> · {{ stack.git.commit.slice(0, 7) }}</template></span>
                </span>
                <UBadge v-if="stack.git.edited && !dirty" color="warning" variant="subtle" size="sm" :label="t('git.edited')" />
                <UButton size="sm" color="neutral" variant="outline" icon="i-lucide-refresh-cw" :label="t('git.check')" :loading="gitBusy" @click="checkGit" />
              </template>
              <UButton size="sm" color="neutral" variant="ghost" :icon="stack.git ? undefined : 'i-lucide-git-branch'" :label="t(stack.git ? 'git.settings' : 'git.connect')" :disabled="dirty" @click="gitOpen = true" />
            </div>
            <UAlert
              v-if="gitNext"
              color="info"
              variant="subtle"
              icon="i-lucide-git-branch"
              :title="t('git.loaded', { commit: gitNext.commit.slice(0, 7) })"
              :description="[t('git.loadedText'), stack.git?.edited ? t('git.overEdits') : '', gitNote?.relative ? t('git.relativeText') : '', gitNote?.env ? t('git.envKept') : ''].filter(Boolean).join(' ')"
              :actions="[{ label: t('git.discard'), color: 'neutral', variant: 'outline', onClick: () => { compose = saved.compose; env = saved.env } }]"
            />
            <StackEditor v-model:compose="compose" v-model:env="env" :readonly="!canManage || (!managed && readable)" />
            <UAlert v-if="saveError" color="error" variant="subtle" icon="i-lucide-circle-alert" :description="saveError" class="whitespace-pre-wrap" />
            <div v-if="canManage && (managed || !readable)" class="flex flex-wrap gap-2">
              <UButton icon="i-lucide-rocket" :label="t('docker.stacks.saveDeploy')" :loading="saving" :disabled="!compose.trim() || (!dirty && managed)" @click="deployEdits" />
              <UButton color="neutral" variant="outline" :label="t('docker.stacks.save')" :disabled="!compose.trim() || (!dirty && managed)" @click="save(false)" />
              <UButton icon="i-lucide-list-checks" color="neutral" variant="ghost" :label="t('composeBuilder.review.open')" :disabled="!compose.trim()" @click="review('inspect')" />
            </div>
          </section>
        </template>
      </div>

      <UpdatePreflight :node="node" :scope="updateScope" :enabled="canUpdate" @close="updateScope = null" @confirm="updateStack" />
      <LazyStackLiveComparison
        v-if="liveOpen" v-model:open="liveOpen" :node="node" :project="name" :saved-compose="stack?.compose ?? ''"
        :has-env="!!stack?.env.length" :eligible="liveEligible" :source-available="!!stack && !loadError"
      />
      <LazyStackLiveLogs
        v-if="stackLogsOpen" v-model:open="stackLogsOpen" :node="node" :project="name" :stack="stack" :available="!!stack && !loadError"
      />
      <LazyStackChangeReview v-if="reviewOpen" v-model:open="reviewOpen" :before="reviewBefore" :proposed="proposal" :proceeding="reviewIntent !== 'inspect'" @proceed="reviewed" />
      <JobModal v-model:open="runner.open.value" :node="node" :job="runner.job.value" @finished="runner.finished" />

      <UModal v-model:open="gitOpen" :title="t('git.settings')" :description="t('git.intro')" :ui="{ content: 'sm:max-w-2xl' }">
        <template #body>
          <LazyGitSource :node="node" :stack="name" :source="stack?.git" @loaded="fromGit">
            <UButton v-if="stack?.git" type="button" color="neutral" variant="ghost" :label="t('git.off')" @click="gitDetach" />
          </LazyGitSource>
        </template>
      </UModal>

      <UModal v-model:open="removeOpen" :title="t('docker.stacks.removeTitle', { name })">
        <template #body>
          <p class="text-sm text-muted">{{ t('docker.stacks.removeNote') }}</p>
          <UCheckbox v-model="removeVolumes" class="mt-4" color="error" :label="t('docker.stacks.removeVolumes')" />
        </template>
        <template #footer>
          <div class="flex w-full justify-end gap-2">
            <UButton color="neutral" variant="ghost" :label="t('common.cancel')" @click="removeOpen = false" />
            <UButton color="error" :label="t('docker.stacks.remove')" @click="remove" />
          </div>
        </template>
      </UModal>
    </template>
  </UDashboardPanel>
</template>
