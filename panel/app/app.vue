<script setup lang="ts">
import { de, en } from '@nuxt/ui/locale'

// Nuxt UI's own texts (close buttons, empty search, pagination) follow the panel language.
const { locale } = useI18n()
const uiLocale = computed(() => (locale.value === 'de' ? de : en))
</script>

<template>
  <UApp :locale="uiLocale">
    <NuxtLayout>
      <NuxtPage />
    </NuxtLayout>
  </UApp>
</template>
