<script setup lang="ts">
definePageMeta({ role: 'admin' })

type Source = { schema: string; name: string }
type RecordRow = { key: string | null; id: string | null; fields: Record<string, string> }
const { t } = useI18n()
const route = useRoute()
const mongo = computed(() => route.query.engine === 'mongodb')
const endpoint = computed(() => `/api/database-browser/${encodeURIComponent(String(route.params.id))}`)
const secure = ref(false)
onMounted(() => { secure.value = window.isSecureContext })
const { data: support } = await useAsyncData('database-browser-support', () => api<{ enabled: boolean }>('/api/database-browser'))

const username = ref('')
const password = ref('')
const database = ref('app')
const connected = ref(false)
const busy = ref(false)
const error = ref('')
const success = ref('')
const objects = ref<Source[]>([])
const selected = ref<Source | null>(null)
const records = ref<RecordRow[]>([])
const offset = ref(0)
const filter = ref('')
const columns = computed(() => [...new Set(records.value.flatMap(r => Object.keys(r.fields)))].slice(0, 40))
const visible = computed(() => {
  const term = filter.value.trim().toLowerCase()
  return records.value.filter(r => !term || Object.values(r.fields).some(v => v.toLowerCase().includes(term)))
})
const document = ref<RecordRow | null>(null)
const documentOpen = computed({ get: () => !!document.value, set: (open) => { if (!open) document.value = null } })
const editor = ref<{ row: RecordRow; field: string; before: string } | null>(null)
const editorOpen = computed({ get: () => !!editor.value, set: (open) => { if (!open && !busy.value) editor.value = null } })
const draft = ref('')

async function request<T>(operation: Record<string, unknown>) {
  return api<T>(endpoint.value, { method: 'POST', body: { username: username.value, password: password.value, database: database.value, operation } })
}
async function connect() {
  if (busy.value || !secure.value || !support.value?.enabled || !username.value || !password.value) return
  busy.value = true
  error.value = ''
  try {
    objects.value = (await request<{ objects: Source[] }>({ kind: 'list' })).objects
    connected.value = true
  } catch (e) {
    error.value = apiError(e)
    password.value = ''
  } finally { busy.value = false }
}
function disconnect() {
  if (busy.value) return
  password.value = ''
  connected.value = false
  objects.value = []
  selected.value = null
  records.value = []
  editor.value = null
  document.value = null
  offset.value = 0
  filter.value = ''
  error.value = ''
  success.value = ''
}
onBeforeUnmount(() => { password.value = '' })
async function load(src: Source, page: number, keepStatus = false) {
  if (busy.value) return
  busy.value = true
  error.value = ''
  if (!keepStatus) success.value = ''
  try {
    const data = await request<{ rows: RecordRow[] }>({ kind: 'rows', schema: src.schema, table: src.name, offset: page })
    selected.value = src
    records.value = data.rows
    offset.value = page
  } catch (e) { error.value = apiError(e) }
  finally { busy.value = false }
}
function atomic(raw: string) {
  try {
    const val = JSON.parse(raw)
    if (val === null || typeof val !== 'object') return true
    return mongo.value && !Array.isArray(val) && Object.keys(val).length === 1 && /^\$number(?:Int|Long|Double|Decimal)$/.test(Object.keys(val)[0]!)
  } catch { return false }
}
function editable(row: RecordRow, field: string) {
  return !busy.value && !!row.key && !!row.id && row.key !== field && field !== '_id' &&
    /^[a-zA-Z_][a-zA-Z0-9_]{0,62}$/.test(field) && atomic(row.fields[field] ?? '')
}
function edit(row: RecordRow, field: string) {
  if (!editable(row, field)) return
  const before = row.fields[field]!
  draft.value = before
  document.value = null
  editor.value = { row, field, before }
}
async function save() {
  const src = selected.value
  const edit = editor.value
  if (busy.value || !src || !edit || !atomic(draft.value) || draft.value === edit.before) return
  busy.value = true
  error.value = ''
  success.value = ''
  try {
    await request({ kind: 'update', schema: src.schema, table: src.name, field: edit.field, key: edit.row.key, id: edit.row.id, before: edit.before, after: draft.value })
    editor.value = null
    success.value = t('databaseBrowser.saved')
  } catch (e) { error.value = apiError(e) }
  finally { busy.value = false }
  if (!editor.value) await load(src, offset.value, true)
}
</script>

<template>
  <UDashboardPanel id="database-browser">
    <template #header>
      <UDashboardNavbar :title="t('databaseBrowser.title')">
        <template #leading>
          <UButton to="/databases" color="neutral" variant="ghost" icon="i-lucide-arrow-left" :aria-label="t('databases.title')" />
        </template>
        <template #right>
          <UButton v-if="connected" size="sm" color="neutral" variant="outline" :label="t('databaseBrowser.disconnect')" :disabled="busy" @click="disconnect" />
        </template>
      </UDashboardNavbar>
    </template>

    <template #body>
      <div class="mx-auto w-full max-w-7xl min-w-0 space-y-4 py-2">
        <UAlert v-if="!secure || !support?.enabled" color="warning" variant="subtle" icon="i-lucide-lock" :title="t(!secure ? 'databaseBrowser.httpsRequired' : 'databaseBrowser.disabled')" />
        <UAlert v-if="error && !editor" color="error" variant="subtle" :title="error" />
        <UAlert v-if="success" color="success" variant="subtle" :title="success" />

        <UCard v-if="!connected" class="max-w-lg">
          <template #header>
            <h1 class="font-semibold">{{ t('databaseBrowser.connect') }} · {{ mongo ? 'MongoDB' : 'PostgreSQL' }}</h1>
          </template>
          <form autocomplete="off" class="space-y-4" @submit.prevent="connect">
            <p class="text-sm text-muted">{{ t('databaseBrowser.accountHint') }}</p>
            <UFormField :label="t('databaseBrowser.database')">
              <UInput v-model="database" :maxlength="63" class="w-full" :disabled="busy" />
            </UFormField>
            <UFormField :label="t('databaseBrowser.username')">
              <UInput v-model="username" autocomplete="off" :maxlength="63" class="w-full" :disabled="busy" />
            </UFormField>
            <UFormField :label="t('databaseBrowser.password')">
              <UInput v-model="password" type="password" autocomplete="off" :maxlength="512" class="w-full" :disabled="busy" />
            </UFormField>
            <UButton type="submit" :label="t('databaseBrowser.connect')" :disabled="!secure || !support?.enabled || !username || !password" :loading="busy" />
          </form>
        </UCard>

        <div v-else class="grid min-w-0 items-start gap-4 md:grid-cols-[14rem_minmax(0,1fr)]">
          <aside class="min-w-0 rounded-xl border border-default p-3">
            <p class="mb-2 truncate px-2 text-sm font-medium">{{ database }} · {{ t(mongo ? 'databaseBrowser.collections' : 'databaseBrowser.tables') }}</p>
            <p v-if="!objects.length" class="px-2 text-sm text-muted">{{ t('databaseBrowser.empty') }}</p>
            <ul class="max-h-60 space-y-1 overflow-y-auto md:max-h-[65vh]">
              <li v-for="src in objects" :key="src.schema + '.' + src.name">
                <UButton
                  class="w-full justify-start" color="neutral" :variant="src === selected ? 'subtle' : 'ghost'"
                  :label="mongo ? src.name : src.schema + '.' + src.name" :disabled="busy"
                  :aria-pressed="src === selected" icon="i-lucide-table" @click="load(src, 0)"
                />
              </li>
            </ul>
          </aside>

          <section v-if="selected" class="min-w-0 space-y-3">
            <div class="flex flex-wrap items-center justify-between gap-2">
              <h2 class="truncate text-lg font-semibold">{{ selected.name }}</h2>
              <UInput v-model="filter" icon="i-lucide-search" :aria-label="t('databaseBrowser.filter')" :placeholder="t('databaseBrowser.filter')" />
            </div>
            <p v-if="!visible.length" class="rounded-xl border border-dashed border-default p-5 text-sm text-muted">{{ t('databaseBrowser.noRows') }}</p>
            <div v-else-if="!mongo" class="overflow-x-auto rounded-xl border border-default">
              <table class="w-full text-left text-sm">
                <thead class="bg-elevated text-muted"><tr><th v-for="col in columns" :key="col" class="px-3 py-2 font-medium">{{ col }}</th></tr></thead>
                <tbody class="divide-y divide-default">
                  <tr v-for="(row, index) in visible" :key="row.id ?? index">
                    <td v-for="col in columns" :key="col" class="max-w-56 whitespace-nowrap">
                      <button v-if="editable(row, col)" type="button" class="block w-full truncate px-3 py-2 text-left font-mono hover:bg-elevated hover:text-primary" :aria-label="t('databaseBrowser.editField', { field: col })" @click="edit(row, col)">{{ row.fields[col] }}</button>
                      <span v-else class="block truncate px-3 py-2 font-mono text-muted">{{ row.fields[col] }}</span>
                    </td>
                  </tr>
                </tbody>
              </table>
            </div>
            <ul v-else class="divide-y divide-default rounded-xl border border-default">
              <li v-for="(row, index) in visible" :key="row.id ?? index">
                <button type="button" class="flex w-full items-center gap-2 px-3 py-2 text-left hover:bg-elevated" @click="document = row">
                  <UIcon name="i-lucide-braces" class="shrink-0 text-muted" />
                  <span class="min-w-0 truncate font-mono text-sm">{{ row.id }}</span>
                  <UIcon name="i-lucide-chevron-right" class="ml-auto shrink-0 text-muted" />
                </button>
              </li>
            </ul>
            <div class="flex items-center justify-between text-sm text-muted">
              <UButton color="neutral" variant="ghost" :label="t('databaseBrowser.previous')" :disabled="!offset || busy" @click="load(selected, offset - 25)" />
              <span>{{ t('databaseBrowser.page', { page: offset / 25 + 1 }) }}</span>
              <UButton color="neutral" variant="ghost" :label="t('databaseBrowser.next')" :disabled="records.length < 25 || offset >= 500 || busy" @click="load(selected, offset + 25)" />
            </div>
          </section>
        </div>
      </div>

      <UModal v-model:open="documentOpen" :title="t('databaseBrowser.document')" :ui="{ content: 'sm:max-w-2xl' }">
        <template #body>
          <dl v-if="document" class="divide-y divide-default">
            <div v-for="(value, field) in document.fields" :key="field" class="py-2">
              <div class="flex items-center justify-between">
                <dt class="break-all font-medium">{{ field }}</dt>
                <UButton v-if="editable(document, field)" size="xs" variant="ghost" color="neutral" icon="i-lucide-pencil" :label="t('common.edit')" @click="edit(document, field)" />
              </div>
              <dd class="whitespace-pre-wrap break-all font-mono text-xs text-muted">{{ value }}</dd>
            </div>
          </dl>
        </template>
      </UModal>

      <UModal v-model:open="editorOpen" :dismissible="!busy" :title="t('databaseBrowser.editField', { field: editor?.field ?? '' })">
        <template #body>
          <form v-if="editor" class="space-y-4" @submit.prevent="save">
            <UAlert v-if="error" color="error" variant="subtle" :title="error" />
            <UFormField :label="t('databaseBrowser.value')" :help="t('databaseBrowser.valueHint')">
              <UTextarea v-model="draft" :rows="4" :maxlength="4096" class="w-full font-mono" />
            </UFormField>
            <UButton type="submit" :loading="busy" :disabled="!atomic(draft) || draft === editor.before" :label="t('databaseBrowser.save')" />
          </form>
        </template>
      </UModal>
    </template>
  </UDashboardPanel>
</template>
