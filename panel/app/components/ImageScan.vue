<script setup lang="ts">
/** The result of one image's security check. */
import type { ImageScanResult } from '~/composables/docker'

const open = defineModel<boolean>('open', { default: false })
defineProps<{ name: string; scan: ImageScanResult; canScan: boolean }>()
const emit = defineEmits<{ again: [] }>()
const { t } = useI18n()
const LEVELS = ['critical', 'high', 'medium', 'low', 'unknown'] as const
const colors: Record<string, 'error' | 'warning' | 'neutral'> = { critical: 'error', high: 'warning' }
/** Only the usual CVE and GitHub names become links. */
const link = (id: string) => (/^CVE-\d{4}-\d+$/.test(id) ? `https://nvd.nist.gov/vuln/detail/${id}` : /^GHSA(-[a-z0-9]{4}){3}$/.test(id) ? `https://github.com/advisories/${id}` : undefined)
</script>

<template>
  <USlideover v-model:open="open" :title="name" :description="t('scan.when', { when: formatWhen(scan.time) })" :ui="{ title: 'break-all' }">
    <template #body>
      <div class="space-y-5">
        <UAlert v-if="scan.outdated" color="error" variant="subtle" icon="i-lucide-triangle-alert" :title="t('scan.outdated')" :description="t('scan.outdatedText')" />
        <div class="flex flex-wrap gap-2">
          <template v-for="l in LEVELS" :key="l">
            <UBadge v-if="scan.counts[l]" :color="colors[l] ?? 'neutral'" variant="subtle" :label="`${formatNumber(scan.counts[l])} ${t(`scan.level.${l}`)}`" />
          </template>
          <p v-if="!scan.top.length && !scan.outdated" class="font-medium">{{ t('scan.clean') }}</p>
        </div>
        <p v-if="scan.top.length" class="text-sm text-muted">{{ scan.fixable ? t('scan.fixable', scan.fixable) : t('scan.noFix') }}</p>
        <ul v-if="scan.top.length" class="divide-y divide-default">
          <li v-for="(f, i) in scan.top" :key="i" class="py-2.5 text-sm">
            <p class="flex flex-wrap items-center gap-x-2 gap-y-1">
              <UBadge :color="colors[f.severity] ?? 'neutral'" variant="subtle" size="sm" :label="t(`scan.level.${f.severity}`)" />
              <a v-if="link(f.id)" :href="link(f.id)" target="_blank" rel="noopener noreferrer" class="font-mono text-primary hover:underline">{{ f.id }}</a>
              <span v-else class="font-mono">{{ f.id }}</span>
            </p>
            <p class="mt-1 break-words">{{ f.title }}</p>
            <p class="font-mono text-xs break-all text-muted">{{ f.package }} {{ f.installed }}<template v-if="f.fixed"> · {{ t('scan.fixedIn', { version: f.fixed }) }}</template></p>
          </li>
        </ul>
        <p v-if="scan.top.length >= 40" class="text-xs text-muted">{{ t('scan.more') }}</p>
      </div>
    </template>
    <template v-if="canScan" #footer>
      <UButton color="neutral" variant="outline" icon="i-lucide-refresh-cw" :label="t('scan.again')" @click="emit('again')" />
    </template>
  </USlideover>
</template>
