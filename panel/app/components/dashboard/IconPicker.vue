<script setup lang="ts">
/** Pick an icon from the dashboard-icons set by name, or paste an image URL. */
const model = defineModel<string | undefined>({ default: '' })
const props = defineProps<{ name: string; url: string }>()
const { t } = useI18n()

const catalog = useState<string[] | null>('icon-catalog', () => null)
const catalogError = ref<string | null>(null)
async function loadCatalog() {
  if (catalog.value) return
  try {
    catalog.value = await api<string[]>('/api/dashboard/icons')
  } catch (e) {
    catalogError.value = apiError(e)
  }
}
onMounted(loadCatalog)

const query = ref('')
const term = computed(() => iconSlug(query.value || props.name))
const matches = computed(() => {
  const all = catalog.value ?? []
  const q = term.value
  if (!q) return []
  const starts = all.filter((n) => n.startsWith(q))
  const contains = all.filter((n) => !n.startsWith(q) && n.includes(q))
  return [...starts, ...contains].slice(0, 24)
})
</script>

<template>
  <div class="space-y-2">
    <div class="flex items-center gap-3">
      <AppIcon :icon="model" :name="name || '?'" :url="url" />
      <UInput v-model="model" :placeholder="t('dashboard.icon.auto')" class="flex-1 font-mono" size="sm">
        <template v-if="model" #trailing>
          <UButton icon="i-lucide-x" size="xs" color="neutral" variant="link" :aria-label="t('dashboard.icon.clear')" @click="model = ''" />
        </template>
      </UInput>
    </div>
    <UInput v-model="query" icon="i-lucide-search" size="sm" class="w-full" :placeholder="t('dashboard.icon.search')" />
    <p v-if="catalogError" class="text-xs text-muted">{{ t('dashboard.icon.offline') }}</p>
    <div v-else-if="matches.length" class="grid grid-cols-8 gap-1">
      <UTooltip v-for="n in matches" :key="n" :text="n">
        <button
          type="button"
          class="flex aspect-square items-center justify-center rounded-md p-1.5 ring-primary transition hover:bg-elevated"
          :class="model === n ? 'bg-elevated ring-2' : ''"
          :aria-label="n"
          @click="model = n"
        >
          <img :src="`/api/dashboard/icon?src=${n}`" alt="" class="size-7 object-contain" loading="lazy" />
        </button>
      </UTooltip>
    </div>
    <p v-else-if="catalog && term" class="text-xs text-muted">{{ t('dashboard.icon.noMatch') }}</p>
  </div>
</template>
