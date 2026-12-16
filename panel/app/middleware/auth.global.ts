export default defineNuxtRouteMiddleware(async (to) => {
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
  if (authed.value && to.path === '/login') return navigateTo('/')
})
