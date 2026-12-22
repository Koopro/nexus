<script setup lang="ts">
import type { Appearance } from '~/composables/useDashboard'

const { t, locale, locales, setLocale } = useI18n()
const toast = useToast()
const colorMode = useColorMode()
const { doc, load, save } = useDashboard()

onMounted(() => {
  if (!doc.value) load().catch((e) => toast.add({ title: t('dashboard.loadFailed'), description: apiError(e), color: 'error' }))
})

const { simple } = useSimple()
const look = computed(() => doc.value?.appearance ?? DEFAULT_APPEARANCE)
const title = ref('')
watch(() => doc.value?.title, (v) => (title.value = v ?? ''), { immediate: true })

// Each choice shows at once and is saved right away: no Save button to forget.
const saving = ref(false)
async function update(patch: Partial<Appearance>, extra: { title?: string } = {}) {
  if (!doc.value) return
  const next = { ...doc.value, ...extra, appearance: { ...doc.value.appearance, ...patch } }
  applyAppearance(next.appearance)
  saving.value = true
  try {
    await save(next)
  } catch (e) {
    applyAppearance(doc.value.appearance)
    toast.add({ title: t('dashboard.saveFailed'), description: apiError(e), color: 'error' })
  } finally {
    saving.value = false
  }
}

// Nuxt UI reuses the --color-neutral-* names for the chosen gray tone, so that one swatch is fixed.
const swatch = (c: string) => (c === 'neutral' ? 'oklch(0.556 0 0)' : `var(--color-${c}-500)`)

const modes = computed(() => [
  { value: 'system', label: t('appearance.mode.system'), icon: 'i-lucide-monitor' },
  { value: 'light', label: t('appearance.mode.light'), icon: 'i-lucide-sun' },
  { value: 'dark', label: t('appearance.mode.dark'), icon: 'i-lucide-moon' },
])
const viewItems = computed(() => [
  { value: 'simple', label: t('appearance.simple'), description: t('appearance.simpleHint') },
  { value: 'full', label: t('appearance.full'), description: t('appearance.fullHint') },
])
const startItems = computed(() => [
  { value: 'overview', label: t('nav.overview'), description: t('appearance.startOverview') },
  { value: 'dashboard', label: t('nav.dashboard'), description: t('appearance.startDashboard') },
])
</script>

<template>
  <UDashboardPanel id="appearance">
    <template #header>
      <UDashboardNavbar :title="t('nav.personalize')">
        <template #leading><UDashboardSidebarCollapse /></template>
        <template #right>
          <span v-if="saving" class="text-xs text-muted">{{ t('common.saving') }}</span>
        </template>
      </UDashboardNavbar>
    </template>
    <template #body>
      <div class="mx-auto w-full max-w-2xl space-y-10 py-2">
        <section>
          <p class="text-muted">{{ t('appearance.intro') }}</p>
        </section>

        <section class="space-y-3">
          <h2 class="font-semibold">{{ t('appearance.viewTitle') }}</h2>
          <URadioGroup :model-value="simple ? 'simple' : 'full'" :items="viewItems" variant="card" @update:model-value="(v) => update({ simple: v === 'simple' })" />
          <p class="text-xs text-muted">{{ t('appearance.simpleNote') }}</p>
        </section>

        <section class="space-y-3">
          <h2 class="font-semibold">{{ t('common.language') }}</h2>
          <div class="flex flex-wrap gap-2">
            <UButton
              v-for="l in locales"
              :key="l.code"
              :label="l.name"
              :color="l.code === locale ? 'primary' : 'neutral'"
              :variant="l.code === locale ? 'soft' : 'outline'"
              :trailing-icon="l.code === locale ? 'i-lucide-check' : undefined"
              @click="setLocale(l.code)"
            />
          </div>
          <p class="text-xs text-muted">{{ t('appearance.languageHint') }}</p>
        </section>

        <section class="space-y-3">
          <h2 class="font-semibold">{{ t('appearance.modeTitle') }}</h2>
          <div class="flex flex-wrap gap-2">
            <UButton
              v-for="m in modes"
              :key="m.value"
              :icon="m.icon"
              :label="m.label"
              :color="colorMode.preference === m.value ? 'primary' : 'neutral'"
              :variant="colorMode.preference === m.value ? 'soft' : 'outline'"
              @click="colorMode.preference = m.value"
            />
          </div>
        </section>

        <section class="space-y-3">
          <h2 class="font-semibold">{{ t('appearance.accent') }}</h2>
          <div class="grid w-fit grid-cols-8 gap-2" role="radiogroup" :aria-label="t('appearance.accent')">
            <UTooltip v-for="c in PRIMARY_COLORS" :key="c" :text="t(`appearance.colors.${c}`)">
              <button
                type="button"
                role="radio"
                :aria-checked="look.primary === c"
                :aria-label="t(`appearance.colors.${c}`)"
                class="flex size-9 items-center justify-center rounded-full ring-offset-2 ring-offset-(--ui-bg) transition hover:scale-110"
                :class="look.primary === c ? 'ring-2 ring-(--ui-text)' : ''"
                :style="{ background: swatch(c) }"
                @click="update({ primary: c })"
              >
                <UIcon v-if="look.primary === c" name="i-lucide-check" class="size-4 text-white" />
              </button>
            </UTooltip>
          </div>
        </section>

        <section class="space-y-3">
          <h2 class="font-semibold">{{ t('appearance.neutral') }}</h2>
          <div class="flex flex-wrap gap-2">
            <UButton
              v-for="c in NEUTRAL_COLORS"
              :key="c"
              :label="t(`appearance.colors.${c}`)"
              :color="look.neutral === c ? 'primary' : 'neutral'"
              :variant="look.neutral === c ? 'soft' : 'outline'"
              @click="update({ neutral: c })"
            >
              <template #leading><span class="size-3.5 rounded-full" :style="{ background: swatch(c) }" /></template>
            </UButton>
          </div>
        </section>

        <section class="space-y-3">
          <h2 class="font-semibold">{{ t('appearance.radius') }}</h2>
          <div class="flex flex-wrap gap-2">
            <UButton
              v-for="r in RADII"
              :key="r"
              :color="look.radius === r ? 'primary' : 'neutral'"
              :variant="look.radius === r ? 'soft' : 'outline'"
              :label="t(`appearance.radii.${String(r).replace('.', '_')}`)"
              @click="update({ radius: r })"
            >
              <template #leading><span class="size-4 border-2 border-current border-r-0 border-b-0" :style="{ borderTopLeftRadius: `${r * 1.6}rem` }" /></template>
            </UButton>
          </div>
        </section>

        <section class="space-y-3">
          <h2 class="font-semibold">{{ t('appearance.startTitle') }}</h2>
          <URadioGroup :model-value="look.start" :items="startItems" variant="card" @update:model-value="(v) => update({ start: v as Appearance['start'] })" />
          <UFormField :label="t('appearance.boardTitle')" :hint="t('appearance.boardTitleHint')">
            <UInput v-model="title" :placeholder="t('nav.dashboard')" class="w-full" @change="update({}, { title: title.trim() || undefined })" />
          </UFormField>
          <UButton to="/dashboard" icon="i-lucide-layout-dashboard" :label="t('appearance.openBoard')" color="neutral" variant="outline" />
        </section>
      </div>
    </template>
  </UDashboardPanel>
</template>
