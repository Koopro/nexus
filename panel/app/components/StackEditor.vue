<script setup lang="ts">
/** Compose file and .env side by side, monospace, with tab inserting spaces. */
defineProps<{ readonly?: boolean }>()
const compose = defineModel<string>('compose', { required: true })
const env = defineModel<string>('env', { required: true })
const { t } = useI18n()

function indent(e: KeyboardEvent) {
  const el = e.target as HTMLTextAreaElement
  const { selectionStart: a, selectionEnd: b, value } = el
  el.value = `${value.slice(0, a)}  ${value.slice(b)}`
  el.selectionStart = el.selectionEnd = a + 2
  el.dispatchEvent(new Event('input'))
}
</script>

<template>
  <div class="grid gap-4 lg:grid-cols-[2fr_1fr]">
    <UFormField :label="t('docker.stacks.composeFile')">
      <UTextarea
        v-model="compose"
        :readonly="readonly"
        :rows="22"
        autoresize
        :maxrows="40"
        spellcheck="false"
        autocapitalize="off"
        :placeholder="t('docker.stacks.placeholder')"
        class="w-full"
        :ui="{ base: 'font-mono text-[13px] leading-relaxed' }"
        @keydown.tab.prevent="indent"
      />
    </UFormField>
    <UFormField :label="t('docker.stacks.envFile')" :help="t('docker.stacks.envHint')">
      <UTextarea
        v-model="env"
        :readonly="readonly"
        :rows="8"
        autoresize
        :maxrows="30"
        spellcheck="false"
        autocapitalize="off"
        placeholder="TZ=Europe/Berlin"
        class="w-full"
        :ui="{ base: 'font-mono text-[13px] leading-relaxed' }"
      />
    </UFormField>
  </div>
</template>
