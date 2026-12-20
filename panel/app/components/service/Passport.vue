<script setup lang="ts">
import type { PassportTarget, PassportView } from '~/utils/servicePassport'
import type { Container } from '~/composables/types'

const props = defineProps<{
  node: string
  service: string
  stack: string | null
  volumes: { name: string; destination: string }[]
  mountsKnown: boolean
}>()
const { t } = useI18n()
const { can } = useMe()
const { nodes } = useNodes()
const { states } = useFleet()
const { monitors } = useMonitors()
const { plans, available: backupsAvailable } = useBackups()
const route = computed(() => `/api/service-passports/${encodeURIComponent(props.node)}/${encodeURIComponent(props.service)}`)
const here = computed(() => linkKey({ kind: 'service', node: props.node, id: props.service }))
const host = computed(() => nodes.value.find(n => n.id === props.node))
const metadata = ref<PassportView | null>(null)
const loading = ref(false)
const edit = ref(false)
const saving = ref(false)
const failed = ref(false)
const saveError = ref<'conflict' | 'saveFailed' | null>(null)
const note = ref('')
const draft = ref<PassportTarget[]>([])
const selected = ref('')
const editor = ref<HTMLFormElement | null>(null)
const byteCount = computed(() => new TextEncoder().encode(note.value).length)
const tooLong = computed(() => byteCount.value > 800)
let active = true
onBeforeUnmount(() => { active = false })

async function load() {
  if (loading.value || saving.value) return
  loading.value = true
  failed.value = false
  try {
    metadata.value = await api<PassportView>(route.value)
    edit.value = false
    saveError.value = null
  } catch {
    failed.value = true
    metadata.value = null
  } finally {
    loading.value = false
  }
}
onMounted(load)

async function openEditor() {
  note.value = metadata.value?.passport?.note ?? ''
  draft.value = [...(metadata.value?.passport?.depends_on ?? [])]
  selected.value = ''
  saveError.value = null
  edit.value = true
  await nextTick()
  editor.value?.scrollIntoView({ block: 'nearest' })
  editor.value?.querySelector('textarea')?.focus({ preventScroll: true })
}
async function save() {
  if (!edit.value || saving.value || tooLong.value || !metadata.value || saveError.value === 'conflict') return
  saving.value = true
  saveError.value = null
  try {
    const next = await api<PassportView>(route.value, {
      method: 'PUT',
      body: { revision: metadata.value.passport?.revision ?? null, note: note.value, depends_on: draft.value },
    })
    if (!active) return
    metadata.value = next
    edit.value = false
  } catch (e) {
    saveError.value = (e as { statusCode?: number }).statusCode === 409 ? 'conflict' : 'saveFailed'
  } finally {
    saving.value = false
  }
}

type Linked = { target: PassportTarget; name: string; to: string; detail: string; status: string }
const catalog = computed(() => {
  const links = new Map<string, Linked>()
  function add(row: Linked) { links.set(linkKey(row.target), row) }
  for (const n of nodes.value) {
    const state = states.value[n.id]
    add({
      target: { kind: 'machine', id: n.id }, name: n.name, to: `/nodes/${encodeURIComponent(n.id)}`,
      detail: t('passport.machine'), status: state?.error ? 'offline' : state?.system ? 'reachable' : 'unknown',
    })
    // Don't expose names or show a healthy state based on stale/inaccessible Docker inventory.
    if (!state?.system || state.error || state.containersUnavailable) continue
    const groups = new Map<string, Container[]>()
    for (const container of state.containers ?? []) {
      const id = serviceKey(container.id, container.compose_project, container.compose_service)
      if (!id) continue
      const group = groups.get(id) ?? []
      group.push(container)
      groups.set(id, group)
    }
    for (const [id, containers] of groups) {
      const first = containers[0]!
      const representative = containers.find(c => c.state === 'running') ?? first
      add({
        target: { kind: 'service', node: n.id, id }, name: first.compose_service || first.name,
        to: `/nodes/${encodeURIComponent(n.id)}/containers/${encodeURIComponent(representative.id)}?tab=passport`,
        detail: first.compose_project ? `${n.name} · ${first.compose_project}` : n.name,
        status: serviceState(containers),
      })
    }
  }
  for (const m of monitors.value ?? []) {
    const age = Date.now() / 1000 - (m.last_check ?? 0)
    const fresh = age >= 0 && age <= Math.max(90, 3 * m.interval)
    add({
      target: { kind: 'monitor', id: m.id }, name: m.name, to: `/monitors/${encodeURIComponent(m.id)}`,
      detail: t('passport.monitor'), status: fresh && m.status === 'up' ? 'reachable' : fresh && m.status === 'down' ? 'offline' : 'unknown',
    })
  }
  return links
})

const choices = computed(() => {
  const taken = new Set(draft.value.map(linkKey))
  taken.add(here.value)
  return [...catalog.value]
    .filter(([key]) => !taken.has(key))
    .sort(([, a], [, b]) => a.name.localeCompare(b.name))
})
function addSelected() {
  const link = catalog.value.get(selected.value)
  if (link && draft.value.length < 12 && selected.value !== here.value && !draft.value.some(d => linkKey(d) === selected.value)) {
    draft.value.push(link.target)
  }
  selected.value = ''
}
const relationGroups = computed(() => [
  { title: t('passport.dependsOn'), empty: t('passport.noDependencies'), targets: metadata.value?.passport?.depends_on ?? [] },
  { title: t('passport.usedBy'), empty: t('passport.noDependents'), targets: metadata.value?.used_by ?? [] },
].map(group => ({
  ...group,
  links: group.targets.flatMap(target => {
    const row = catalog.value.get(linkKey(target))
    return row ? [row] : []
  }),
})))
function tone(status: string) {
  return ['offline', 'stopped', 'unhealthy'].includes(status) ? 'warning'
    : status === 'partial' ? 'warning'
    : ['reachable', 'running'].includes(status) ? 'success' : 'neutral'
}
const volumeRows = computed(() => props.volumes.map(volume => ({
  ...volume,
  plans: backupsAvailable.value ? volumePlans(plans.value ?? [], props.node, volume.name) : null,
})))
</script>

<template>
  <div class="space-y-4 pb-5">
    <div class="flex flex-wrap items-start justify-between gap-3">
      <div>
        <p class="mb-1 text-[11px] font-semibold tracking-widest text-primary uppercase">{{ t('passport.kicker') }}</p>
        <h1 class="text-xl font-semibold">{{ t('passport.title') }}</h1>
        <p class="mt-1 max-w-prose text-sm text-muted">{{ t('passport.summary') }}</p>
      </div>
      <div class="flex flex-wrap gap-2">
        <UButton icon="i-lucide-refresh-cw" color="neutral" variant="outline" size="sm" :label="t('passport.reload')" :loading="loading" :disabled="saving || edit" @click="load" />
        <UButton v-if="can('operator') && metadata && !edit" icon="i-lucide-pencil" size="sm" :label="t('passport.edit')" @click="openEditor" />
      </div>
    </div>

    <div class="grid gap-3 sm:grid-cols-2">
      <section class="min-w-0 space-y-3 rounded-xl border border-default p-4">
        <h2 class="flex items-center gap-2 text-sm font-semibold"><UIcon name="i-lucide-server" class="size-4 text-primary" />{{ t('passport.location') }}</h2>
        <dl class="space-y-2 text-sm">
          <div class="flex flex-wrap justify-between gap-x-2">
            <dt class="text-muted">{{ t('passport.machine') }}</dt>
            <dd><NuxtLink v-if="host" :to="`/nodes/${encodeURIComponent(node)}`" class="text-primary hover:underline">{{ host.name }}</NuxtLink><span v-else>{{ t('passport.notAvailable') }}</span></dd>
          </div>
          <div class="flex flex-wrap justify-between gap-x-2">
            <dt class="text-muted">{{ t('passport.stack') }}</dt>
            <dd class="min-w-0 break-all"><NuxtLink v-if="stack" :to="`/nodes/${encodeURIComponent(node)}/stacks/${encodeURIComponent(stack)}`" class="text-primary hover:underline">{{ stack }}</NuxtLink><span v-else>{{ t('passport.standalone') }}</span></dd>
          </div>
        </dl>
      </section>

      <section class="min-w-0 space-y-3 rounded-xl border border-default p-4">
        <h2 class="flex items-center gap-2 text-sm font-semibold"><UIcon name="i-lucide-hard-drive" class="size-4 text-primary" />{{ t('passport.backups') }}</h2>
        <p v-if="!mountsKnown" class="text-sm text-muted">{{ t('passport.mountsUnknown') }}</p>
        <p v-else-if="!volumeRows.length" class="text-sm text-muted">{{ t('passport.noVolumes') }}</p>
        <ul v-else class="space-y-2">
          <li v-for="v in volumeRows" :key="`${v.name}:${v.destination}`" class="min-w-0 rounded-lg bg-elevated/45 px-3 py-2">
            <p class="break-all font-mono text-xs font-medium">{{ v.name }} <span class="font-normal text-muted">→ {{ v.destination }}</span></p>
            <p v-if="!v.plans" class="mt-1 text-xs text-muted">{{ t('passport.notAvailable') }}</p>
            <UBadge v-else-if="!v.plans.length" color="neutral" variant="outline" size="sm" class="mt-1" :label="t('passport.notLinked')" />
            <ul v-else class="mt-1 space-y-1">
              <li v-for="p in v.plans" :key="p.id" class="flex flex-wrap items-center gap-x-2 gap-y-1 text-xs">
                <NuxtLink :to="`/backups/${encodeURIComponent(p.id)}`" class="break-all text-primary hover:underline">{{ p.name }}</NuxtLink>
                <span class="text-muted">{{ p.paused ? t('passport.planPaused') : p.last_success ? t('passport.lastSuccess', { date: dateTime(p.last_success) }) : t('passport.noSuccess') }}</span>
              </li>
            </ul>
          </li>
        </ul>
        <p class="text-xs text-muted">{{ t('passport.backupHint') }}</p>
      </section>
    </div>

    <ServiceRunbook :key="here" :node="node" :service="service" />

    <UAlert v-if="failed" color="warning" variant="subtle" icon="i-lucide-triangle-alert" :title="t('passport.loadFailed')" />
    <USkeleton v-else-if="!metadata" class="h-28 rounded-xl" />
    <template v-else>
      <div class="grid gap-3 sm:grid-cols-2">
        <section v-for="group in relationGroups" :key="group.title" class="min-w-0 space-y-2 rounded-xl border border-default p-4">
          <h2 class="flex items-center gap-2 text-sm font-semibold"><UIcon name="i-lucide-network" class="size-4 text-primary" />{{ group.title }}</h2>
          <p v-if="!group.targets.length" class="text-sm text-muted">{{ group.empty }}</p>
          <ul v-else class="space-y-1">
            <li v-for="link in group.links" :key="linkKey(link.target)" class="flex min-w-0 flex-wrap items-center justify-between gap-x-2 gap-y-1 rounded-lg bg-elevated/45 px-3 py-2">
              <div class="min-w-0">
                <NuxtLink :to="link.to" class="block break-all text-sm font-medium hover:text-primary">{{ link.name }}</NuxtLink>
                <p class="break-all text-xs text-muted">{{ link.detail }}</p>
              </div>
              <UBadge :color="tone(link.status)" variant="subtle" size="sm" :label="t(`passport.status.${link.status}`)" />
            </li>
          </ul>
          <p v-if="group.targets.length > group.links.length" class="text-xs text-muted">{{ t('passport.hidden') }}</p>
        </section>
      </div>
      <p v-if="metadata.more_used_by" class="text-xs text-muted">{{ t('passport.incomingLimit') }}</p>
      <p class="text-xs text-muted">{{ t('passport.dependencyHint') }}</p>

      <section v-if="!edit" class="space-y-2 rounded-xl border border-default p-4">
        <h2 class="flex items-center gap-2 text-sm font-semibold"><UIcon name="i-lucide-file-text" class="size-4 text-primary" />{{ t('passport.note') }}</h2>
        <p class="whitespace-pre-wrap break-words text-sm" :class="{ 'text-muted': !metadata.passport?.note }">{{ metadata.passport?.note || t('passport.noNote') }}</p>
      </section>
      <form v-else ref="editor" class="space-y-4 rounded-xl border border-default p-4" @submit.prevent="save">
        <UFormField :label="t('passport.note')" :description="t('passport.noteHint')" :error="tooLong ? t('passport.noteTooLong') : false">
          <UTextarea v-model="note" :disabled="saving" :rows="3" class="w-full" />
        </UFormField>
        <div class="space-y-2">
          <p class="text-sm font-medium">{{ t('passport.dependsOn') }}</p>
          <ul v-if="draft.length" class="space-y-1">
            <li v-for="(link, i) in draft" :key="linkKey(link)" class="flex items-center justify-between gap-2 rounded-lg bg-elevated/45 px-3 py-1 text-sm">
              <span class="min-w-0 break-all">{{ catalog.get(linkKey(link))?.name ?? t('passport.notAvailable') }}</span>
              <UButton type="button" size="xs" color="neutral" variant="ghost" icon="i-lucide-x" :aria-label="t('passport.removeLink')" :disabled="saving" @click="draft.splice(i, 1)" />
            </li>
          </ul>
          <div class="flex flex-wrap items-center gap-2">
            <select v-model="selected" :aria-label="t('passport.choose')" :disabled="draft.length >= 12 || saving" class="min-w-0 max-w-full rounded-md border border-default bg-default px-2 py-2 text-sm">
              <option value="">{{ t('passport.choose') }}</option>
              <option v-for="[key, link] in choices" :key="key" :value="key">{{ link.name }} · {{ link.detail }}</option>
            </select>
            <UButton type="button" icon="i-lucide-plus" size="sm" color="neutral" variant="outline" :label="t('passport.add')" :disabled="!selected || draft.length >= 12 || saving" @click="addSelected" />
          </div>
        </div>
        <UAlert v-if="saveError" color="warning" variant="subtle" icon="i-lucide-triangle-alert" :title="t(`passport.${saveError}`)" />
        <div class="flex flex-wrap gap-2">
          <UButton type="submit" :label="t('common.save')" :loading="saving" :disabled="tooLong || saveError === 'conflict'" />
          <UButton type="button" color="neutral" variant="outline" :label="t('common.cancel')" :disabled="saving" @click="edit = false" />
          <UButton v-if="saveError === 'conflict'" type="button" color="neutral" variant="outline" :label="t('passport.discardReload')" @click="load" />
        </div>
      </form>
    </template>
  </div>
</template>
