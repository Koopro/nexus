<script setup lang="ts">
import type { DropdownMenuItem } from '@nuxt/ui'
import type { Role, User } from '~/composables/useAccount'

definePageMeta({ role: 'admin' })

const { t } = useI18n()
const toast = useToast()
const { me } = useMe()

const users = ref<User[]>([])
const loading = ref(true)
async function load() {
  try {
    users.value = (await api<{ users: User[] }>('/api/users')).users
  } catch (e) {
    toast.add({ title: t('common.requestFailed'), description: apiError(e), color: 'error' })
  } finally {
    loading.value = false
  }
}
onMounted(load)

const roleItems = computed(() => ROLES.map((r) => ({ label: t(`account.roles.${r}`), value: r, description: t(`account.roleText.${r}`) })))
const roleColor = (r: Role) => (r === 'admin' ? 'primary' : r === 'operator' ? 'info' : 'neutral') as 'primary' | 'info' | 'neutral'

// New account / new password
const MIN = 10
const form = reactive({ open: false, mode: 'create' as 'create' | 'password', id: '', username: '', password: '', role: 'viewer' as Role })
const formBusy = ref(false)
const formError = ref<string | null>(null)
function openCreate() {
  Object.assign(form, { open: true, mode: 'create', id: '', username: '', password: '', role: 'viewer' })
  formError.value = null
}
function openPassword(u: User) {
  Object.assign(form, { open: true, mode: 'password', id: u.id, username: u.username, password: '' })
  formError.value = null
}
function generate() {
  const bytes = crypto.getRandomValues(new Uint8Array(12))
  const abc = 'abcdefghjkmnpqrstuvwxyzABCDEFGHJKMNPQRSTUVWXYZ23456789'
  form.password = Array.from(bytes, (b) => abc[b % abc.length]).join('')
}
async function submitForm() {
  formBusy.value = true
  formError.value = null
  try {
    if (form.mode === 'create') {
      await api('/api/users', { method: 'POST', body: { username: form.username.trim(), password: form.password, role: form.role } })
      toast.add({ title: t('users.created', { name: form.username.trim() }), description: t('users.tellThem'), color: 'success' })
    } else {
      await api(`/api/users/${form.id}`, { method: 'PUT', body: { password: form.password } })
      toast.add({ title: t('users.passwordSet', { name: form.username }), color: 'success' })
    }
    form.open = false
    await load()
  } catch (e) {
    formError.value = apiError(e)
  } finally {
    formBusy.value = false
  }
}

async function edit(u: User, body: Record<string, unknown>, done?: string) {
  try {
    await api(`/api/users/${u.id}`, { method: 'PUT', body })
    if (done) toast.add({ title: done, color: 'success' })
    await load()
  } catch (e) {
    toast.add({ title: t('common.requestFailed'), description: apiError(e), color: 'error' })
    await load()
  }
}
async function post(u: User, action: string, done: string) {
  try {
    await api(`/api/users/${u.id}/${action}`, { method: 'POST' })
    toast.add({ title: done, color: 'success' })
    await load()
  } catch (e) {
    toast.add({ title: t('common.requestFailed'), description: apiError(e), color: 'error' })
  }
}

const removing = ref<User | null>(null)
async function remove() {
  const u = removing.value
  if (!u) return
  try {
    await api(`/api/users/${u.id}`, { method: 'DELETE' })
    toast.add({ title: t('users.deleted', { name: u.username }), color: 'success' })
    removing.value = null
    await load()
  } catch (e) {
    toast.add({ title: t('common.requestFailed'), description: apiError(e), color: 'error' })
  }
}

function menu(u: User): DropdownMenuItem[][] {
  const self = u.id === me.value?.id
  return [
    [
      { label: t('users.setPassword'), icon: 'i-lucide-key-round', onSelect: () => openPassword(u) },
      ...(u.two_factor
        ? [{ label: t('users.reset2fa'), icon: 'i-lucide-shield-off', onSelect: () => post(u, 'reset-2fa', t('users.reset2faDone', { name: u.username })) }]
        : []),
      ...(u.sessions
        ? [{ label: t('users.signOut'), icon: 'i-lucide-log-out', onSelect: () => post(u, 'sign-out', t('users.signedOut', { name: u.username })) }]
        : []),
    ],
    self
      ? []
      : [
          u.disabled
            ? { label: t('users.enable'), icon: 'i-lucide-user-check', onSelect: () => edit(u, { disabled: false }) }
            : { label: t('users.disable'), icon: 'i-lucide-user-x', onSelect: () => edit(u, { disabled: true }, t('users.disabledDone', { name: u.username })) },
          { label: t('common.delete'), icon: 'i-lucide-trash-2', color: 'error' as const, onSelect: () => (removing.value = u) },
        ],
  ]
}
</script>

<template>
  <UDashboardPanel id="users">
    <template #header>
      <UDashboardNavbar :title="t('users.title')">
        <template #leading><UDashboardSidebarCollapse /></template>
        <template #right>
          <UButton icon="i-lucide-user-plus" :label="t('users.add')" @click="openCreate" />
        </template>
      </UDashboardNavbar>
    </template>
    <template #body>
      <div class="mx-auto w-full max-w-3xl space-y-6 py-2">
        <section>
          <h1 class="text-2xl font-semibold tracking-tight">{{ t('users.title') }}</h1>
          <p class="mt-1 text-muted">{{ t('users.intro') }}</p>
        </section>

        <ul class="divide-y divide-default rounded-xl border border-default">
          <li v-if="loading" class="px-4 py-6 text-center text-sm text-muted">{{ t('common.loading') }}</li>
          <li v-for="u in users" :key="u.id" class="flex flex-wrap items-center gap-3 px-4 py-3" :class="u.disabled ? 'opacity-60' : ''">
            <UAvatar :alt="u.username" size="md" />
            <div class="min-w-0 flex-1">
              <p class="flex items-center gap-2 font-medium">
                <span class="truncate">{{ u.username }}</span>
                <UBadge v-if="u.id === me?.id" color="neutral" variant="subtle" size="sm" :label="t('users.you')" />
                <UBadge v-if="u.disabled" color="warning" variant="subtle" size="sm" :label="t('users.disabled')" />
              </p>
              <p class="flex flex-wrap items-center gap-x-2 text-xs text-muted">
                <span class="inline-flex items-center gap-1">
                  <UIcon :name="u.two_factor ? 'i-lucide-shield-check' : 'i-lucide-shield'" :class="u.two_factor ? 'text-success' : ''" />
                  {{ u.two_factor ? t('account.tfa.on') : t('users.no2fa') }}
                </span>
                <span>· {{ t('users.lastLogin', { when: formatWhen(u.last_login) }) }}</span>
                <span v-if="u.sessions">· {{ t('users.sessions', { n: u.sessions }, u.sessions) }}</span>
              </p>
            </div>
            <USelect
              :model-value="u.role"
              :items="roleItems"
              size="sm"
              class="w-36"
              :color="roleColor(u.role)"
              :aria-label="t('users.role')"
              @update:model-value="(r) => r !== u.role && edit(u, { role: r }, t('users.roleChanged', { name: u.username, role: t(`account.roles.${r}`) }))"
            />
            <UDropdownMenu :items="menu(u)" :content="{ align: 'end' }">
              <UButton icon="i-lucide-ellipsis" color="neutral" variant="ghost" :aria-label="t('users.more')" />
            </UDropdownMenu>
          </li>
        </ul>

        <section class="grid gap-3 sm:grid-cols-3">
          <div v-for="r in ROLES" :key="r" class="rounded-xl border border-default p-4">
            <UBadge :color="roleColor(r)" variant="subtle" :label="t(`account.roles.${r}`)" />
            <p class="mt-2 text-sm text-muted">{{ t(`users.roleDetail.${r}`) }}</p>
          </div>
        </section>
      </div>

      <UModal v-model:open="form.open" :title="form.mode === 'create' ? t('users.add') : t('users.setPasswordFor', { name: form.username })">
        <template #body>
          <form id="user-form" class="space-y-4" @submit.prevent="submitForm">
            <UFormField v-if="form.mode === 'create'" :label="t('login.username')">
              <UInput v-model="form.username" autocomplete="off" autocapitalize="none" spellcheck="false" autofocus class="w-full" />
            </UFormField>
            <UFormField :label="t('login.password')" :hint="t('users.passwordHint', { min: MIN })">
              <UInput v-model="form.password" type="text" autocomplete="new-password" spellcheck="false" class="w-full font-mono" :autofocus="form.mode === 'password'">
                <template #trailing>
                  <UButton size="xs" color="neutral" variant="link" icon="i-lucide-dices" :aria-label="t('users.generate')" @click="generate" />
                </template>
              </UInput>
            </UFormField>
            <UFormField v-if="form.mode === 'create'" :label="t('users.role')">
              <USelect v-model="form.role" :items="roleItems" class="w-full" />
            </UFormField>
            <p v-if="form.mode === 'password'" class="text-sm text-muted">{{ t('users.passwordSignsOut') }}</p>
            <UAlert v-if="formError" color="error" variant="subtle" :title="formError" icon="i-lucide-circle-alert" />
          </form>
        </template>
        <template #footer>
          <div class="flex w-full justify-end gap-2">
            <UButton color="neutral" variant="ghost" :label="t('common.cancel')" @click="form.open = false" />
            <UButton
              type="submit"
              form="user-form"
              :loading="formBusy"
              :disabled="form.password.length < MIN || (form.mode === 'create' && !form.username.trim())"
              :label="form.mode === 'create' ? t('users.create') : t('common.save')"
            />
          </div>
        </template>
      </UModal>

      <UModal :open="!!removing" :title="t('users.deleteTitle', { name: removing?.username })" @update:open="(o) => !o && (removing = null)">
        <template #body>
          <p class="text-sm text-muted">{{ t('users.deleteText') }}</p>
        </template>
        <template #footer>
          <div class="flex w-full justify-end gap-2">
            <UButton color="neutral" variant="ghost" :label="t('common.cancel')" @click="removing = null" />
            <UButton color="error" :label="t('common.delete')" @click="remove" />
          </div>
        </template>
      </UModal>
    </template>
  </UDashboardPanel>
</template>
