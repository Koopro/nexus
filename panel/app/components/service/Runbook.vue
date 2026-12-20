<script setup lang="ts">
import type { Runbook, RunbookDraft } from '~/utils/serviceRunbook'

const props = defineProps<{ node: string; service: string }>()
const { t } = useI18n()
const { can } = useMe()
const endpoint = computed(() => `/api/service-passports/${encodeURIComponent(props.node)}/${encodeURIComponent(props.service)}/runbook`)
const runbook = ref<Runbook | null>(null)
const loaded = ref(false)
const loading = ref(false)
const editing = ref(false)
const saving = ref(false)
const loadFailed = ref(false)
const saveError = ref<'saveFailed' | 'conflict' | null>(null)
const draft = ref<RunbookDraft>({ instructions: '', steps: [], links: [] })
const checked = ref<number[]>([])
const editor = ref<HTMLFormElement | null>(null)
const valid = computed(() => validRunbookDraft(draft.value))
const links = computed(() => (runbook.value?.links ?? []).flatMap((link) => {
  const url = runbookUrl(link.url)
  return url ? [{ label: link.label, href: url.href, host: url.host }] : []
}))

function clearDraft() {
  draft.value = { instructions: '', steps: [], links: [] }
}

function accept(next: Runbook | null) {
  runbook.value = next
  loaded.value = true
  checked.value = []
  editing.value = false
  saveError.value = null
}

async function load() {
  if (loading.value || saving.value) return
  loading.value = true
  loadFailed.value = false
  try {
    accept(await api<Runbook | null>(endpoint.value))
  } catch {
    loadFailed.value = true
  } finally {
    loading.value = false
  }
}
onMounted(load)

async function edit() {
  const current = runbook.value
  draft.value = current
    ? { instructions: current.instructions, steps: [...current.steps], links: current.links.map(l => ({ ...l })) }
    : { instructions: '', steps: [], links: [] }
  saveError.value = null
  editing.value = true
  await nextTick()
  editor.value?.scrollIntoView({ block: 'nearest' })
  editor.value?.querySelector('textarea')?.focus({ preventScroll: true })
}

async function save() {
  if (!editing.value || saving.value || loading.value || !valid.value || !loaded.value || loadFailed.value || saveError.value === 'conflict') return
  saving.value = true
  saveError.value = null
  try {
    accept(await api<Runbook | null>(endpoint.value, {
      method: 'PUT',
      body: { revision: runbook.value?.revision ?? null, ...draft.value },
    }))
  } catch (e) {
    saveError.value = (e as { statusCode?: number }).statusCode === 409 ? 'conflict' : 'saveFailed'
  } finally {
    saving.value = false
  }
}
</script>

<template>
  <section v-if="runbook || can('operator') || loadFailed" class="min-w-0 space-y-4 rounded-xl border border-default p-4" aria-labelledby="runbook-title">
    <div class="flex flex-wrap items-start justify-between gap-2">
      <div>
        <h2 id="runbook-title" class="flex items-center gap-2 text-sm font-semibold">
          <UIcon name="i-lucide-book-open-check" class="size-4 text-primary" />{{ t('runbook.title') }}
        </h2>
        <p v-if="editing || (loaded && !runbook)" class="mt-1 text-xs text-muted">{{ t('runbook.intro') }}</p>
      </div>
      <UButton
        v-if="loaded && can('operator') && !editing && !loadFailed"
        type="button" size="sm" color="neutral" variant="outline"
        :icon="runbook ? 'i-lucide-pencil' : 'i-lucide-plus'"
        :label="t(runbook ? 'runbook.edit' : 'runbook.add')" @click="edit"
      />
    </div>

    <div v-if="loadFailed && !editing" class="space-y-2">
      <UAlert color="warning" variant="subtle" icon="i-lucide-triangle-alert" :title="t('runbook.loadFailed')" />
      <UButton type="button" size="sm" color="neutral" variant="outline" :label="t('passport.reload')" @click="load" />
    </div>
    <USkeleton v-else-if="loading && !editing" class="h-16 rounded-lg" />

    <form v-else-if="editing" ref="editor" class="space-y-4" @submit.prevent="save">
      <UFormField :label="t('runbook.instructions')" :description="t('runbook.textHint')">
        <UTextarea v-model="draft.instructions" :disabled="saving" :rows="3" class="w-full" />
      </UFormField>
      <fieldset class="min-w-0 space-y-2">
        <legend class="text-sm font-medium">{{ t('runbook.checklist') }}</legend>
        <div v-for="(_, i) in draft.steps" :key="i" class="flex min-w-0 items-center gap-2">
          <UInput v-model="draft.steps[i]" :disabled="saving" :aria-label="t('runbook.step', { number: i + 1 })" class="min-w-0 flex-1" />
          <UButton type="button" size="sm" color="neutral" variant="ghost" icon="i-lucide-x" :aria-label="t('runbook.removeStep', { number: i + 1 })" :disabled="saving" @click="draft.steps.splice(i, 1)" />
        </div>
        <UButton type="button" size="sm" color="neutral" variant="outline" icon="i-lucide-plus" :label="t('runbook.addStep')" :disabled="saving || draft.steps.length >= runbookLimits.steps" @click="draft.steps.push('')" />
      </fieldset>
      <fieldset class="min-w-0 space-y-2">
        <legend class="text-sm font-medium">{{ t('runbook.links') }}</legend>
        <p class="text-xs text-muted">{{ t('runbook.linksHint') }}</p>
        <div v-for="(link, i) in draft.links" :key="i" class="grid min-w-0 gap-2 rounded-lg bg-elevated/45 p-3 sm:grid-cols-[minmax(0,1fr)_minmax(0,2fr)_auto] sm:items-end">
          <UFormField :label="t('runbook.linkLabel')" class="min-w-0">
            <UInput v-model="link.label" :disabled="saving" class="w-full" />
          </UFormField>
          <UFormField :label="t('runbook.linkAddress')" class="min-w-0">
            <UInput v-model="link.url" type="url" autocomplete="off" :disabled="saving" placeholder="https://docs.example.test" class="w-full" />
          </UFormField>
          <UButton type="button" size="sm" color="neutral" variant="ghost" icon="i-lucide-x" :aria-label="t('runbook.removeLink', { number: i + 1 })" :disabled="saving" class="justify-self-start" @click="draft.links.splice(i, 1)" />
        </div>
        <UButton type="button" size="sm" color="neutral" variant="outline" icon="i-lucide-plus" :label="t('runbook.addLink')" :disabled="saving || draft.links.length >= runbookLimits.links" @click="draft.links.push({ label: '', url: '' })" />
      </fieldset>
      <p v-if="!valid" class="text-xs text-warning" aria-live="polite">{{ t('runbook.invalid') }}</p>
      <UAlert v-if="loadFailed" color="warning" variant="subtle" icon="i-lucide-triangle-alert" :title="t('runbook.loadFailed')" />
      <UAlert v-if="saveError" color="warning" variant="subtle" icon="i-lucide-triangle-alert" :title="t(`runbook.${saveError}`)" />
      <div class="flex flex-wrap gap-2">
        <UButton type="submit" :label="t('common.save')" :loading="saving" :disabled="!valid || loading || saveError === 'conflict'" />
        <UButton type="button" color="neutral" variant="outline" :label="t('common.cancel')" :disabled="saving || loading" @click="editing = false" />
        <UButton v-if="saveError === 'conflict'" type="button" color="neutral" variant="outline" :label="t('passport.discardReload')" :disabled="loading" @click="load" />
        <UButton v-else-if="runbook" type="button" color="neutral" variant="ghost" :label="t('runbook.clearDraft')" :disabled="saving || loading" @click="clearDraft" />
      </div>
    </form>

    <template v-else-if="runbook">
      <p v-if="runbook.instructions" class="whitespace-pre-wrap break-words text-sm">{{ runbook.instructions }}</p>
      <div v-if="runbook.steps.length" class="space-y-2">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <h3 class="text-xs font-semibold tracking-wider text-muted uppercase">{{ t('runbook.checklist') }}</h3>
          <span class="text-xs text-muted" role="status">{{ t('runbook.progress', { done: checked.length, total: runbook.steps.length }) }}</span>
        </div>
        <ol class="space-y-1">
          <li v-for="(step, i) in runbook.steps" :key="i">
            <label class="flex min-w-0 cursor-pointer items-start gap-2 rounded-lg bg-elevated/45 px-3 py-2 text-sm">
              <input v-model="checked" type="checkbox" :value="i" class="mt-0.5 size-4 shrink-0 rounded accent-primary">
              <span class="min-w-0 break-words" :class="{ 'text-muted line-through': checked.includes(i) }">{{ step }}</span>
            </label>
          </li>
        </ol>
        <p class="text-xs text-muted">{{ t('runbook.localChecks') }}</p>
      </div>
      <ul v-if="links.length" class="flex flex-wrap gap-2">
        <li v-for="(link, i) in links" :key="i" class="min-w-0 max-w-full">
          <a :href="link.href" target="_blank" rel="noopener noreferrer" referrerpolicy="no-referrer"
            class="inline-flex max-w-full flex-wrap items-center gap-x-2 gap-y-1 rounded-md border border-default px-2 py-1 text-xs text-primary hover:underline">
            <UIcon name="i-lucide-external-link" class="size-3 shrink-0" />
            <span class="min-w-0 break-all">{{ link.label }}</span>
            <span class="min-w-0 break-all text-muted">{{ link.host }}</span>
          </a>
        </li>
      </ul>
    </template>
  </section>
</template>
