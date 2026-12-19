<script setup lang="ts">
const props = defineProps<{ node: string }>()
const emit = defineEmits<{ choose: [image: string] }>()
const open = defineModel<boolean>('open', { required: true })
const { t } = useI18n()
const { info } = useNodeInfo(() => props.node)

interface Repo { repo: string; official: boolean; stars: number | null; pulls: number | null }
interface Tag { name: string; digest: string | null; platforms: string[] }

const query = ref('')
const official = ref(false)
const matches = ref<Repo[] | null>(null)
const picked = ref<Repo | null>(null)
const tags = ref<Tag[] | null>(null)
const selectedTag = ref('')
const pinned = ref(true)
const activeTag = computed(() => tags.value?.find(tag => tag.name === selectedTag.value))
const busy = ref(false)
const error = ref<'limited' | 'unavailable' | null>(null)
const arch = computed(() => ({
  x86_64: 'amd64', amd64: 'amd64', aarch64: 'arm64', arm64: 'arm64', arm: 'arm', armv7l: 'arm/v7',
  armv6l: 'arm/v6', riscv64: 'riscv64', i686: '386', s390x: 's390x', powerpc64le: 'ppc64le',
} as Record<string, string>)[info.value?.arch ?? ''])
const mismatch = computed(() => Boolean(arch.value && activeTag.value?.platforms.length
  && !activeTag.value.platforms.some(p => p === `linux/${arch.value}`
    || p.startsWith(`linux/${arch.value}/`))))
const cache = new Map<string, { expires: number; data: unknown }>()
let run = 0

watch(open, (value) => {
  if (value) return
  ++run
  busy.value = false
  error.value = null
  picked.value = null
  matches.value = null
  tags.value = null
})
watch(() => props.node, () => {
  open.value = false
  cache.clear()
})

async function request<T>(path: string, set: (data: T) => void) {
  if (busy.value) return
  error.value = null
  const key = `${props.node}/${path}`
  const current = cache.get(key)
  if (current && current.expires > Date.now()) {
    set(current.data as T)
    return
  }
  const id = ++run
  busy.value = true
  try {
    const data = await api<T>(nodePath(props.node, path))
    if (run !== id) return
    cache.delete(key)
    if (cache.size >= 8) cache.delete(cache.keys().next().value!)
    cache.set(key, { expires: Date.now() + 120_000, data })
    set(data)
  } catch (e) {
    if (run !== id) return
    const err = e as { statusCode?: number; status?: number }
    error.value = (err.statusCode ?? err.status) === 429 ? 'limited' : 'unavailable'
  } finally {
    if (run === id) busy.value = false
  }
}
const canSearch = computed(() => /^[a-z0-9][a-z0-9._-]{0,62}[a-z0-9]$|^[a-z0-9]$/.test(query.value.trim()) && !query.value.includes('..'))

function find(popular = false) {
  if (busy.value || (!popular && !canSearch.value)) return
  matches.value = null
  if (popular) query.value = ''
  const params = new URLSearchParams(popular ? { popular: 'true' } : { q: query.value.trim(), official: String(official.value) })
  request<Repo[]>(`images/discovery?${params}`, result => { matches.value = result })
}

function pick(repo: Repo) {
  picked.value = repo
  tags.value = null
  selectedTag.value = ''
  pinned.value = true
  request<Tag[]>(`images/discovery/tags?${new URLSearchParams({ repo: repo.repo })}`, result => { tags.value = result })
}

function back() {
  ++run
  busy.value = false
  error.value = null
  picked.value = null
  tags.value = null
}

function choose() {
  const tag = activeTag.value
  if (!picked.value || !tag || mismatch.value) return
  const exactImage = `docker.io/${picked.value.repo}:${tag.name}${pinned.value && tag.digest ? `@${tag.digest}` : ''}`
  emit('choose', exactImage)
  open.value = false
}
</script>

<template>
  <UModal v-model:open="open" :title="t('composeBuilder.discovery.title')" :description="t('composeBuilder.discovery.description')" :ui="{ content: 'sm:max-w-2xl' }">
    <template #body>
      <div class="space-y-4">
        <template v-if="!picked">
          <div class="flex flex-wrap gap-2">
            <UInput v-model="query" icon="i-lucide-search" :aria-label="t('composeBuilder.discovery.query')" placeholder="alpine" maxlength="64" class="min-w-0 flex-1 font-mono" @keydown.enter.prevent="find()" />
            <UButton type="button" :label="t('composeBuilder.discovery.search')" :disabled="!canSearch || busy" @click="find()" />
          </div>
          <div class="flex flex-wrap items-center gap-x-4 gap-y-2">
            <UCheckbox v-model="official" :label="t('composeBuilder.discovery.officialOnly')" />
            <UButton type="button" variant="outline" color="neutral" icon="i-lucide-star" :label="t('composeBuilder.discovery.popular')" :disabled="busy" @click="find(true)" />
          </div>
          <ul v-if="matches?.length" class="divide-y divide-default rounded-lg border border-default">
            <li v-for="repo in matches" :key="repo.repo">
              <button type="button" class="flex w-full items-center gap-2 px-3 py-2.5 text-left hover:bg-elevated/50" @click="pick(repo)">
                <span class="min-w-0 flex-1">
                  <span class="block break-all font-mono text-sm font-medium">{{ repo.repo }}</span>
                  <span v-if="repo.stars != null || repo.pulls != null" class="text-xs text-muted">
                    {{ repo.stars != null ? t('composeBuilder.discovery.stars', { n: formatNumber(repo.stars) }) : t('composeBuilder.discovery.pulls', { n: formatNumber(repo.pulls ?? 0) }) }}
                  </span>
                </span>
                <UBadge v-if="repo.official" color="info" variant="subtle" :label="t('composeBuilder.discovery.official')" />
                <UIcon name="i-lucide-chevron-right" class="size-4 shrink-0 text-muted" />
              </button>
            </li>
          </ul>
          <p v-else-if="matches" class="text-sm text-muted">{{ t('composeBuilder.discovery.empty') }}</p>
        </template>
        <template v-else>
          <UButton type="button" variant="ghost" color="neutral" icon="i-lucide-arrow-left" :label="t('composeBuilder.discovery.results')" @click="back" />
          <div class="rounded-lg border border-default bg-elevated/25 p-3">
            <div class="flex flex-wrap items-center gap-2">
              <p class="break-all font-mono text-sm font-semibold">docker.io/{{ picked.repo }}</p>
              <UBadge v-if="picked.official" color="info" variant="subtle" :label="t('composeBuilder.discovery.official')" />
            </div>
            <p class="mt-1 text-xs text-muted">{{ t('composeBuilder.discovery.tagHint') }}</p>
          </div>
          <UFormField v-if="tags?.length" :label="t('composeBuilder.discovery.tag')">
            <USelect v-model="selectedTag" :items="tags.map(tag => tag.name)" :placeholder="t('composeBuilder.discovery.selectTag')" class="w-full font-mono" />
          </UFormField>
          <p v-else-if="tags" class="text-sm text-muted">{{ t('composeBuilder.discovery.noTags') }}</p>
          <template v-if="activeTag">
            <div class="flex flex-wrap items-center gap-1">
              <UBadge v-for="p in activeTag.platforms" :key="p" variant="subtle" color="neutral" class="font-mono" :label="p" />
              <span v-if="!activeTag.platforms.length" class="text-xs text-muted">{{ t('composeBuilder.discovery.noPlatforms') }}</span>
            </div>
            <UAlert v-if="mismatch" icon="i-lucide-triangle-alert" color="warning" variant="subtle" :description="t('composeBuilder.discovery.mismatch', { arch })" />
            <template v-if="activeTag.digest">
              <p class="break-all font-mono text-xs text-muted">{{ activeTag.digest }}</p>
              <UCheckbox v-model="pinned" :label="t('composeBuilder.discovery.pin')" />
            </template>
          </template>
          <UButton type="button" icon="i-lucide-check" :label="t('composeBuilder.discovery.choose')" :disabled="!activeTag || mismatch || busy" @click="choose" />
        </template>
        <p v-if="busy" aria-live="polite" class="text-sm text-muted">{{ t('composeBuilder.discovery.loading') }}</p>
        <UAlert v-if="error" color="warning" variant="subtle" icon="i-lucide-triangle-alert" :description="t(`composeBuilder.discovery.${error}`)" />
        <p class="text-xs text-muted">{{ t('composeBuilder.discovery.privacy') }}</p>
      </div>
    </template>
  </UModal>
</template>
