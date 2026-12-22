<script setup lang="ts">
/** Shows exactly what a package may do before an admin installs (or updates) it. */
import type { PPackage } from '~/composables/plugins'

const props = defineProps<{ node: string; source: { official?: string; text?: string } }>()
const emit = defineEmits<{ done: [id: string]; cancel: [] }>()
const { t } = useI18n()
const toast = useToast()

const review = ref<PPackage | null>(null)
const error = ref<string | null>(null)
const busy = ref(false)
/** Actions and forms the admin leaves off. */
const off = ref<Set<string>>(new Set())

onMounted(async () => {
  try {
    review.value = await api<PPackage>(pluginPath(props.node, 'review'), { method: 'POST', body: props.source })
  } catch (e) {
    error.value = apiError(e)
  }
})

const actions = computed(() => Object.entries(review.value?.actions ?? {}).sort((a, b) => (a[1].risk === b[1].risk ? 0 : a[1].risk === 'admin' ? 1 : -1)))
const isNew = (kind: 'action' | 'form', id: string) => review.value?.new_rights?.includes(`${kind}:${id}`)
function toggle(id: string, on: boolean) {
  const s = new Set(off.value)
  if (on) s.delete(id)
  else s.add(id)
  off.value = s
}

async function install() {
  if (!review.value) return
  busy.value = true
  error.value = null
  try {
    await api(pluginPath(props.node, 'packages'), { method: 'POST', body: { ...props.source, sha256: review.value.sha256, disabled: [...off.value] } })
    toast.add({ title: t('plugins.review.installed', { name: review.value.name }), color: 'success', icon: 'i-lucide-circle-check', duration: 2500 })
    emit('done', review.value.id)
  } catch (e) {
    error.value = apiError(e)
  } finally {
    busy.value = false
  }
}
</script>

<template>
  <div class="space-y-4">
    <UAlert v-if="error" color="error" variant="subtle" icon="i-lucide-circle-alert" :description="error" />
    <USkeleton v-if="!review && !error" class="h-48" />

    <template v-if="review">
      <div class="flex items-start gap-3">
        <UIcon :name="picon(review.icon)" class="mt-1 size-6 shrink-0 text-muted" />
        <div class="min-w-0">
          <p class="font-semibold">
            {{ review.name }} <span class="font-normal text-muted">{{ review.version }}</span>
            <span v-if="review.installed_version" class="text-sm font-normal text-muted"> ({{ t('plugins.review.installedVersion', { v: review.installed_version }) }})</span>
          </p>
          <p v-if="review.description" class="text-sm text-muted">{{ ptext(review.description) }}</p>
        </div>
      </div>

      <UAlert
        v-if="review.source === 'file'"
        color="warning"
        variant="subtle"
        icon="i-lucide-shield-alert"
        :title="t('plugins.review.unchecked')"
        :description="t('plugins.review.uncheckedText')"
      />
      <p v-else class="flex gap-2 text-sm text-muted">
        <UIcon name="i-lucide-badge-check" class="mt-0.5 size-4 shrink-0 text-primary" />{{ t('plugins.review.official') }}
      </p>

      <section>
        <h3 class="text-sm font-semibold">{{ t('plugins.review.reads') }}</h3>
        <p class="text-sm text-muted">{{ t('plugins.review.readsText', { pages: review.pages.map((p) => ptext(p.title)).join(', ') }) }}</p>
      </section>

      <section v-if="actions.length || Object.keys(review.forms).length">
        <h3 class="text-sm font-semibold">{{ t('plugins.review.changes') }}</h3>
        <p class="mb-2 text-sm text-muted">{{ t('plugins.review.changesText') }}</p>
        <ul class="divide-y divide-default rounded-xl border border-default">
          <li v-for="[id, a] in actions" :key="id" class="flex items-center gap-3 px-3 py-2">
            <UCheckbox :model-value="!off.has(id)" @update:model-value="(v: boolean | 'indeterminate') => toggle(id, v === true)" />
            <div class="min-w-0 flex-1">
              <p class="text-sm font-medium">
                {{ ptext(a.label) }}
                <UBadge v-if="isNew('action', id)" size="sm" color="warning" variant="subtle" :label="t('plugins.review.new')" />
              </p>
              <p class="truncate font-mono text-xs text-muted">{{ a.method }} {{ a.path }}</p>
            </div>
            <UBadge :color="a.risk === 'admin' ? 'warning' : 'neutral'" variant="subtle" :label="t(`plugins.risk.${a.risk}`)" />
          </li>
          <li v-for="(f, id) in review.forms" :key="id" class="flex items-center gap-3 px-3 py-2">
            <UCheckbox :model-value="!off.has(String(id))" @update:model-value="(v: boolean | 'indeterminate') => toggle(String(id), v === true)" />
            <div class="min-w-0 flex-1">
              <p class="text-sm font-medium">
                {{ t('plugins.review.form', { title: ptext(f.title), n: f.fields }) }}
                <UBadge v-if="isNew('form', String(id))" size="sm" color="warning" variant="subtle" :label="t('plugins.review.new')" />
              </p>
              <p class="truncate font-mono text-xs text-muted">{{ f.save }}</p>
            </div>
            <UBadge color="warning" variant="subtle" :label="t('plugins.risk.admin')" />
          </li>
        </ul>
      </section>

      <p class="flex gap-2 text-xs text-muted">
        <UIcon name="i-lucide-shield-check" class="mt-0.5 size-4 shrink-0" />{{ t('plugins.review.safety') }}
      </p>
      <p class="font-mono text-[11px] break-all text-dimmed">SHA-256 {{ review.sha256 }}</p>

      <div class="flex gap-2">
        <UButton :loading="busy" :label="review.installed_version ? t('plugins.review.update') : t('plugins.review.install')" @click="install" />
        <UButton color="neutral" variant="ghost" :label="t('common.cancel')" @click="emit('cancel')" />
      </div>
    </template>
  </div>
</template>
