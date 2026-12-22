<script setup lang="ts">
/**
 * Draws a plugin page from the plain data the machine sends. Everything is shown with text
 * bindings: nothing an app or a package says can become HTML in the panel.
 */
import type { PAction, PBlock, PConnection, PPackage } from '~/composables/plugins'

const props = defineProps<{ node: string; conn: PConnection; pkg: PPackage; blocks: PBlock[] }>()
const emit = defineEmits<{ done: []; form: [id: string] }>()

const { t } = useI18n()
const toast = useToast()
const { can } = useMe()

const action = (id: string): PAction | undefined => props.pkg.actions[id]
/** Hidden when the person's role can't press it. */
const usable = (id: string) => {
  const a = action(id)
  return !!a && a.enabled && !props.conn.readonly && can(a.risk === 'admin' ? 'admin' : 'operator')
}

// One pending press: confirmation and typed values first.
const pending = ref<{ id: string; params: Record<string, unknown>; inputs: Record<string, unknown> } | null>(null)
const busy = ref<string | null>(null)

function press(id: string, params: Record<string, unknown> = {}) {
  const a = action(id)
  if (!a) return
  const needsDialog = Object.keys(a.inputs).length > 0 || !!a.confirm || a.risk === 'admin'
  const inputs = Object.fromEntries(Object.entries(a.inputs).map(([k, i]) => [k, i.kind === 'bool' ? false : i.kind === 'number' ? (i.min ?? 0) : '']))
  if (needsDialog) pending.value = { id, params, inputs }
  else run(id, params)
}

async function run(id: string, params: Record<string, unknown>) {
  const a = action(id)
  if (!a || busy.value) return
  busy.value = id + JSON.stringify(params)
  try {
    await api(actionPath(props.node, props.conn.id, id, a.risk), { method: 'POST', body: { params } })
    toast.add({ title: t('plugins.actionDone', { action: ptext(a.label) }), color: 'success', icon: 'i-lucide-circle-check', duration: 2500 })
    pending.value = null
    emit('done')
  } catch (e) {
    toast.add({ title: t('plugins.actionFailed', { action: ptext(a.label) }), description: apiError(e), color: 'error' })
  } finally {
    busy.value = null
  }
}

function setInput(k: string | number, v: unknown) {
  if (pending.value) pending.value.inputs[String(k)] = v
}

const tone = (warn: boolean) => (warn ? 'text-warning' : '')
</script>

<template>
  <div class="space-y-6">
    <template v-for="(b, i) in blocks" :key="i">
      <UAlert v-if="b.type === 'error'" color="warning" variant="subtle" icon="i-lucide-triangle-alert" :title="t('plugins.blockFailed')" :description="b.error" />

      <section v-else-if="b.type === 'stats'">
        <h2 v-if="b.title" class="mb-2 font-semibold">{{ ptext(b.title) }}</h2>
        <div class="grid grid-cols-2 gap-px overflow-hidden rounded-xl border border-default bg-(--ui-border) sm:grid-cols-4">
          <div v-for="(s, j) in b.items" :key="j" class="bg-default px-4 py-3">
            <p class="text-xs text-muted">{{ ptext(s.label) }}</p>
            <p class="mt-0.5 truncate text-lg font-semibold" :class="tone(s.warn)">{{ pformat(s.value, s.format) }}</p>
          </div>
        </div>
      </section>

      <section v-else-if="b.type === 'counts'">
        <h2 v-if="b.title" class="mb-2 font-semibold">{{ ptext(b.title) }}</h2>
        <div class="grid grid-cols-2 gap-px overflow-hidden rounded-xl border border-default bg-(--ui-border) sm:grid-cols-4">
          <div class="bg-default px-4 py-3">
            <p class="text-xs text-muted">{{ ptext(b.total.label) }}</p>
            <p class="num mt-0.5 text-lg font-semibold">{{ b.total.count }}</p>
          </div>
          <div v-for="(g, j) in b.groups" :key="j" class="bg-default px-4 py-3">
            <p class="text-xs text-muted">{{ g.label ? ptext(g.label) : t('plugins.other') }}</p>
            <p class="num mt-0.5 text-lg font-semibold">{{ g.count }}</p>
          </div>
        </div>
      </section>

      <section v-else-if="b.type === 'table'">
        <h2 v-if="b.title" class="mb-2 font-semibold">{{ ptext(b.title) }}</h2>
        <p v-if="!b.rows.length" class="rounded-xl border border-dashed border-default px-4 py-6 text-center text-sm text-muted">
          {{ ptext(b.empty) || t('plugins.noRows') }}
        </p>
        <div v-else class="overflow-x-auto rounded-xl border border-default">
          <table class="w-full text-sm">
            <thead class="bg-elevated/50 text-left text-xs text-muted">
              <tr>
                <th v-for="(c, j) in b.columns" :key="j" class="px-3 py-2 font-medium">{{ ptext(c.label) }}</th>
                <th v-if="b.rows.some((r) => r.actions.some((a) => usable(a.action)))" class="px-3 py-2" />
              </tr>
            </thead>
            <tbody class="divide-y divide-default">
              <tr v-for="(r, j) in b.rows" :key="j">
                <td v-for="(c, k) in r.cells" :key="k" class="px-3 py-2" :class="tone(c.warn)">{{ pformat(c.value, b.columns[k]?.format ?? 'text') }}</td>
                <td v-if="b.rows.some((x) => x.actions.some((a) => usable(a.action)))" class="px-3 py-1.5 text-right whitespace-nowrap">
                  <template v-for="ra in r.actions" :key="ra.action">
                    <UButton
                      v-if="usable(ra.action)"
                      size="xs"
                      color="neutral"
                      variant="ghost"
                      :icon="picon(action(ra.action)?.icon, 'circle-play')"
                      :label="ptext(action(ra.action)?.label)"
                      :loading="busy === ra.action + JSON.stringify(ra.params)"
                      @click="press(ra.action, ra.params)"
                    />
                  </template>
                </td>
              </tr>
            </tbody>
          </table>
        </div>
      </section>

      <section v-else-if="b.type === 'log'">
        <h2 v-if="b.title" class="mb-2 font-semibold">{{ ptext(b.title) }}</h2>
        <pre class="max-h-[32rem] overflow-auto rounded-xl border border-default bg-elevated/50 p-3 font-mono text-xs leading-relaxed whitespace-pre-wrap break-all">{{ b.text || t('plugins.noRows') }}</pre>
      </section>

      <section v-else-if="b.type === 'buttons' && b.actions.some(usable)" class="flex flex-wrap gap-2">
        <template v-for="id in b.actions" :key="id">
          <UButton
            v-if="usable(id)"
            :color="action(id)?.risk === 'admin' ? 'warning' : 'neutral'"
            variant="outline"
            :icon="picon(action(id)?.icon, 'circle-play')"
            :label="ptext(action(id)?.label)"
            :loading="busy === id + '{}'"
            @click="press(id)"
          />
        </template>
      </section>

      <button
        v-else-if="b.type === 'form' && can('admin') && !conn.readonly"
        type="button"
        class="flex w-full items-center gap-3 rounded-xl border border-default px-4 py-3 text-left hover:bg-elevated/50"
        @click="emit('form', b.form)"
      >
        <UIcon name="i-lucide-sliders-horizontal" class="size-5 text-muted" />
        <span class="flex-1 font-medium">{{ ptext(b.title) }}</span>
        <UIcon name="i-lucide-chevron-right" class="size-4 text-dimmed" />
      </button>
    </template>

    <UModal
      :open="!!pending"
      :title="pending ? ptext(action(pending.id)?.label) : ''"
      :description="pending ? ptext(action(pending.id)?.confirm) || (action(pending.id)?.risk === 'admin' ? t('plugins.adminConfirm') : undefined) : undefined"
      @update:open="(o: boolean) => { if (!o) pending = null }"
    >
      <template #body>
        <form v-if="pending" class="space-y-4" @submit.prevent="run(pending.id, { ...pending.params, ...pending.inputs })">
          <UFormField v-for="(inp, k) in action(pending.id)?.inputs" :key="k" :label="ptext(inp.label)">
            <USwitch v-if="inp.kind === 'bool'" :model-value="!!pending.inputs[k]" @update:model-value="(v: boolean) => setInput(k, v)" />
            <UInputNumber v-else-if="inp.kind === 'number'" :model-value="Number(pending.inputs[k])" @update:model-value="(v: number | null) => setInput(k, v)" :min="inp.min ?? undefined" :max="inp.max ?? undefined" class="w-full" />
            <UInput v-else :model-value="String(pending.inputs[k] ?? '')" @update:model-value="(v: string | number) => setInput(k, String(v))" class="w-full" maxlength="500" />
          </UFormField>
          <div class="flex gap-2">
            <UButton type="submit" :color="action(pending.id)?.risk === 'admin' ? 'warning' : 'primary'" :loading="!!busy" :label="ptext(action(pending.id)?.label)" />
            <UButton color="neutral" variant="ghost" :label="t('common.cancel')" @click="pending = null" />
          </div>
        </form>
      </template>
    </UModal>
  </div>
</template>
