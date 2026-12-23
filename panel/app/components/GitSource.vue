<script setup lang="ts">
/** Where a stack's compose file is kept in Git. Reading it only fills the editor. */
import type { GitCompose, GitSource } from '~/composables/docker'

const props = defineProps<{ node: string; stack?: string; source?: GitSource | null }>()
const emit = defineEmits<{ loaded: [file: GitCompose, source: GitSource] }>()
const { t } = useI18n()

const form = reactive<GitSource>({ url: '', branch: '', path: '', token: '', commit: '', hash: '' })
watch(
  () => props.source,
  (s) => s && Object.assign(form, { url: s.url, branch: s.branch, path: s.path, token: s.token }),
  { immediate: true },
)
const busy = ref(false)
const error = ref('')
async function read() {
  busy.value = true
  error.value = ''
  try {
    const source = { ...form, commit: '', hash: '' }
    const file = await api<GitCompose>(nodePath(props.node, 'git/compose'), { method: 'POST', body: { stack: props.stack, source } })
    emit('loaded', file, { ...source, path: file.path, commit: file.commit, hash: file.hash })
  } catch (e) {
    error.value = apiError(e)
  } finally {
    busy.value = false
  }
}
defineExpose({ read })
</script>

<template>
  <!-- Not a form of its own: it also sits inside the one for a new stack. -->
  <div class="space-y-4 rounded-xl border border-default p-4" @keydown.enter.prevent="form.url && read()">
    <UFormField :label="t('git.url')" :help="t('git.urlHelp')"><UInput v-model="form.url" type="url" placeholder="https://github.com/you/homelab" class="w-full font-mono" /></UFormField>
    <div class="grid gap-3 sm:grid-cols-3">
      <UFormField :label="t('git.path')" :hint="t('uptime.form.optional')"><UInput v-model="form.path" placeholder="media/compose.yaml" class="w-full font-mono" /></UFormField>
      <UFormField :label="t('git.branch')" :hint="t('uptime.form.optional')"><UInput v-model="form.branch" placeholder="main" class="w-full font-mono" /></UFormField>
      <UFormField :label="t('git.token')" :hint="t('uptime.form.optional')"><UInput v-model="form.token" type="password" autocomplete="off" class="w-full" /></UFormField>
    </div>
    <p class="text-xs text-muted">{{ t('git.tokenHelp') }}</p>
    <UAlert v-if="error" color="error" variant="subtle" icon="i-lucide-circle-alert" :title="error" />
    <div class="flex flex-wrap gap-2">
      <UButton type="button" color="neutral" variant="outline" icon="i-lucide-download" :label="t('git.read')" :loading="busy" :disabled="!form.url.trim()" @click="read" />
      <slot />
    </div>
  </div>
</template>
