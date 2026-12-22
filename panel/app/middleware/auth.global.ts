import type { Role, User } from '~/composables/useAccount'

export default defineNuxtRouteMiddleware(async (to) => {
  // Public status pages need no sign-in and must not reveal whether the hub is set up.
  if (to.meta.public) return
  // A fresh hub has no password yet: everything leads to first-run setup.
  const { status, load } = useSetup()
  if (status.value === null) {
    try {
      await load()
    } catch {
      status.value = { needs_password: false }
    }
  }
  if (status.value?.needs_password) {
    // The installer's link carries the setup code behind the #.
    const code = /^#code=([A-Za-z0-9-]{16,24})$/.exec(to.hash)?.[1]
    if (code) useState<string>('setup-link-code').value = code
    if (to.path !== '/setup') return navigateTo('/setup')
    return
  }

  const authed = useState<boolean | null>('authed', () => null)
  const { me, can } = useMe()
  // Fetched again after sign-in, when the account is not known yet.
  if (authed.value === null || (authed.value && !me.value)) {
    try {
      const res = await $fetch<{ authenticated: boolean; user?: User | null }>('/api/auth/me')
      authed.value = res.authenticated
      me.value = res.user ?? null
    } catch {
      authed.value = false
    }
  }
  if (!authed.value && to.path !== '/login') return navigateTo('/login')
  // Pages for one role and up, e.g. definePageMeta({ role: 'admin' }).
  const need = to.meta.role as Role | undefined
  if (authed.value && need && !can(need)) return navigateTo('/')
  // Loaded before sign-in, the status had only the public part; fetch the rest once.
  if (authed.value && status.value?.guide_done === undefined) await load().catch(() => {})
  if (authed.value && to.path === '/login') return navigateTo('/')
})
