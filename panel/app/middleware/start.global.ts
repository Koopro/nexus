/** The first visit to "/" goes to the page chosen as start page in Personalize. */
export default defineNuxtRouteMiddleware((to) => {
  const done = useState('start-redirect', () => false)
  if (done.value || !import.meta.client) return
  if (to.path === '/login' || to.path === '/setup') return
  done.value = true
  if (to.path === '/' && cachedAppearance()?.start === 'dashboard') return navigateTo('/dashboard')
})
