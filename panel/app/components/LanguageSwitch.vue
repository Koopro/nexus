<script setup lang="ts">
/** Language menu for the sidebar footer and the login page. The choice is kept in a cookie. */
const { locale, locales, setLocale, t } = useI18n()
const items = computed(() =>
  locales.value.map((l) => ({
    label: l.name ?? l.code,
    icon: l.code === locale.value ? 'i-lucide-check' : undefined,
    onSelect: () => setLocale(l.code),
  })),
)
</script>

<template>
  <UDropdownMenu :items="items" :content="{ side: 'top', align: 'start' }">
    <UTooltip :text="t('common.language')">
      <UButton icon="i-lucide-languages" color="neutral" variant="ghost" :aria-label="t('common.language')" />
    </UTooltip>
  </UDropdownMenu>
</template>
