// The panel is a static SPA. In production the Rust hub serves it and the API from one origin.
// In development, `pnpm dev` proxies /api to a hub running on 127.0.0.1:8790.
export default defineNuxtConfig({
  compatibilityDate: '2026-12-01',
  ssr: false,
  modules: ['@nuxt/ui'],
  css: ['~/assets/css/main.css'],
  devtools: { enabled: false },
  app: {
    head: {
      title: 'Nexus',
      meta: [{ name: 'viewport', content: 'width=device-width, initial-scale=1' }],
      link: [{ rel: 'icon', type: 'image/svg+xml', href: '/favicon.svg' }],
    },
  },
  ui: { fonts: false },
  icon: {
    serverBundle: false,
    clientBundle: {
      scan: true,
      // Picked at runtime per device kind (app/utils/netIcons.ts), so the scanner can't see them.
      icons: ['router', 'network', 'wifi', 'hard-drive', 'server', 'monitor', 'smartphone', 'printer', 'tv', 'lightbulb', 'cctv', 'box', 'circle-question-mark', 'globe'].map((i) => `lucide:${i}`),
    },
  },
  nitro: {
    // Pre-compress the build (.br, .gz) so the hub serves ~4x smaller files without spending CPU.
    compressPublicAssets: { gzip: true, brotli: true },
    devProxy: {
      '/api': { target: process.env.NEXUS_DEV_HUB ?? 'http://127.0.0.1:8790/api', ws: true, changeOrigin: true },
    },
  },
})
