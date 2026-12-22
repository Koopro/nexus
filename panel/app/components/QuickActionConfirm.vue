<script setup lang="ts">
import type { QuickAction } from '~/composables/useQuickActions'

/** One yes before an action picked with Ctrl+K runs. */
const pending = defineModel<QuickAction | null>({ required: true })
const { t } = useI18n()
const toast = useToast()
const busy = ref(false)
async function go() {
  const a = pending.value
  if (!a) return
  busy.value = true
  try {
    await a.run()
    pending.value = null
    toast.add({ title: a.done, color: 'success', icon: 'i-lucide-circle-check', actions: [{ label: t('quick.open'), to: a.to, color: 'neutral', variant: 'outline' }] })
  } catch (e) {
    toast.add({ title: t('quick.failed'), description: apiError(e), color: 'error' })
  } finally {
    busy.value = false
  }
}
</script>

<template>
  <UModal :open="!!pending" :title="pending ? `${pending.title}?` : ''" @update:open="(o: boolean) => { if (!o && !busy) pending = null }">
    <template #footer>
      <div class="flex w-full justify-end gap-2">
        <UButton color="neutral" variant="ghost" :label="t('common.cancel')" :disabled="busy" @click="pending = null" />
        <UButton autofocus :label="t('quick.run')" :loading="busy" @click="go" />
      </div>
    </template>
  </UModal>
</template>
