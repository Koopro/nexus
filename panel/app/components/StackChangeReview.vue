<script setup lang="ts">
import { readVisual, reviewVisual } from '~/utils/composeVisual'

const props = defineProps<{
  before: { compose: string; env: string } | null
  proposed: { compose: string; env: string }
  proceeding: boolean
}>()
const open = defineModel<boolean>('open', { required: true })
const emit = defineEmits<{ proceed: [] }>()
const { t } = useI18n()
const comparison = computed(() => {
  const before = props.before ? readVisual(props.before.compose, props.before.env) : null
  const after = readVisual(props.proposed.compose, props.proposed.env)
  if (!after || (props.before && !before)) return null
  return reviewVisual(before, after)
})
</script>

<template>
  <UModal v-model:open="open" :title="t('composeBuilder.review.title')" :description="t('composeBuilder.review.description')" :ui="{ content: 'sm:max-w-2xl' }">
    <template #body>
      <div class="space-y-3">
        <UAlert v-if="!comparison" color="warning" variant="subtle" icon="i-lucide-triangle-alert" :title="t('composeBuilder.review.unknown')" :description="t('composeBuilder.review.unknownHint')" />
        <p v-else-if="!comparison.length" class="text-sm text-muted">{{ t('composeBuilder.review.empty') }}</p>
        <ul v-else class="divide-y divide-default rounded-lg border border-default">
          <li v-for="(change, i) in comparison" :key="i" class="flex flex-wrap items-start gap-2 px-3 py-2.5">
            <UBadge :color="change.attention ? 'warning' : 'neutral'" variant="subtle" :label="t(`composeBuilder.review.${change.action}`)" />
            <div class="min-w-0 flex-1">
              <p class="break-all text-sm font-medium">{{ change.service }} · {{ t(`composeBuilder.review.field.${change.field}`) }}</p>
              <p v-if="change.value" class="break-all font-mono text-xs text-muted">{{ change.previous ? `${change.previous} → ${change.value}` : change.value }}</p>
            </div>
          </li>
        </ul>
        <p class="text-xs text-muted">{{ t('composeBuilder.review.scope') }}</p>
      </div>
    </template>
    <template #footer>
      <div class="flex w-full flex-wrap justify-end gap-2">
        <UButton type="button" color="neutral" variant="ghost" :label="t('common.cancel')" @click="open = false" />
        <UButton v-if="proceeding && comparison" type="button" icon="i-lucide-rocket" :label="t('docker.stacks.deploy')" @click="open = false; emit('proceed')" />
      </div>
    </template>
  </UModal>
</template>
