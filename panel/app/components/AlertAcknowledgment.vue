<script setup lang="ts">
import type { ActiveAlert } from '~/composables/useAlerts'

const { alert } = defineProps<{ alert: ActiveAlert }>()
const emit = defineEmits<{ changed: [] }>()
const { t } = useI18n()
const { can } = useMe()
const toast = useToast()
const saving = ref(false)

async function change() {
  if (saving.value || !can('operator') || (alert.acknowledgment && !alert.acknowledgment.revision)) return
  saving.value = true
  const ack = alert.acknowledgment
  try {
    await api('/api/alerts/acknowledgment', { method: 'PUT', body: {
      rule: alert.rule, machine: alert.machine, subject: alert.subject,
      since: alert.since, revision: ack?.revision ?? null,
    } })
    emit('changed')
  } catch (error) {
    if ((error as { statusCode?: number }).statusCode === 409) {
      toast.add({ color: 'warning', title: t('alertAck.changed') })
      emit('changed')
    } else {
      toast.add({ color: 'error', title: t('alertAck.failed'), description: apiError(error) })
    }
  } finally { saving.value = false }
}
</script>

<template>
  <div v-if="alert.acknowledgment || can('operator')" class="mt-1 flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1">
    <span v-if="alert.acknowledgment" class="min-w-0 break-words text-xs text-muted">
      {{ t('alertAck.owner', { name: alert.acknowledgment.username }) }}
      <span class="sr-only">{{ formatWhen(alert.acknowledgment.at) }}</span>
    </span>
    <UButton
      v-if="can('operator') && (!alert.acknowledgment || alert.acknowledgment.revision)"
      size="xs" color="neutral" variant="ghost" :loading="saving"
      :icon="alert.acknowledgment ? 'i-lucide-undo-2' : 'i-lucide-hand'"
      :label="t(alert.acknowledgment ? 'alertAck.clear' : 'alertAck.claim')" @click="change"
    />
  </div>
</template>
