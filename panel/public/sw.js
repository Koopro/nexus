// Shows messages from Nexus when the panel is closed. It caches nothing and touches no requests.
self.addEventListener('install', () => self.skipWaiting())
self.addEventListener('activate', (e) => e.waitUntil(self.clients.claim()))

self.addEventListener('push', (e) => {
  let m = {}
  try {
    m = e.data.json()
  } catch {
    // The browser wants to see a notification for every push.
  }
  e.waitUntil(
    self.registration.showNotification(m.title || 'Nexus', {
      body: m.body || '',
      tag: m.tag || undefined,
      renotify: !!m.tag,
      icon: '/icon-192.png',
      data: m.url || '/',
    }),
  )
})

self.addEventListener('notificationclick', (e) => {
  e.notification.close()
  const url = new URL(e.notification.data || '/', self.location.origin)
  if (url.origin !== self.location.origin) return
  e.waitUntil(
    self.clients.matchAll({ type: 'window' }).then(async (open) => {
      const tab = open[0]
      if (!tab) return self.clients.openWindow(url.href)
      await tab.focus()
      return tab.navigate(url.href).catch(() => {})
    }),
  )
})
