<script setup lang="ts">
import type { Job } from '~/composables/docker'

/** A background task in a dialog. Closing it doesn't stop the task. */
const open = defineModel<boolean>('open', { default: false })
const emit = defineEmits<{ finished: [job: Job] }>()
const { t } = useI18n()
const props = defineProps<{ node: string; job: string | null; title?: string }>()
const done = ref<Job | null>(null)
watch(() => props.job, () => (done.value = null))
</script>

<template>
  <UModal v-model:open="open" :title="done?.title ?? title ?? t('docker.job.running')" :ui="{ content: 'sm:max-w-2xl' }">
    <template #body>
      <JobLog v-if="job" :node="node" :job="job" @finished="(j) => { done = j; emit('finished', j) }" />
    </template>
    <template #footer>
      <div class="flex w-full justify-end">
        <UButton :color="done ? 'primary' : 'neutral'" :variant="done ? 'solid' : 'ghost'" :label="t('docker.job.close')" @click="open = false" />
      </div>
    </template>
  </UModal>
</template>
