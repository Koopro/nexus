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
    if (to.path !== '/setup') return navigateTo('/setup')
    return
  }

  const authed = useState<boolean | null>('authed', () => null)
  if (authed.value === null) {
    try {
      const me = await $fetch<{ authenticated: boolean }>('/api/auth/me')
      authed.value = me.authenticated
    } catch {
      authed.value = false
    }
  }
  if (!authed.value && to.path !== '/login') return navigateTo('/login')
  // Loaded before sign-in, the status had only the public part; fetch the rest once.
  if (authed.value && status.value?.guide_done === undefined) await load().catch(() => {})
  if (authed.value && to.path === '/login') return navigateTo('/')
})
