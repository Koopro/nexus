import { readdirSync } from 'node:fs'
import { fileURLToPath } from 'node:url'

// Translations live in i18n/locales/<lang>/<area>.json. Every file in a language folder is loaded,
// so a new feature adds its own file and never edits someone else's. See docs/i18n.md.
const LANGS = [
  { code: 'en', language: 'en-US', name: 'English' },
  { code: 'de', language: 'de-DE', name: 'Deutsch' },
] as const
const localeFiles = (code: string) =>
  readdirSync(fileURLToPath(new URL(`./i18n/locales/${code}`, import.meta.url)))
    .filter((f) => f.endsWith('.json'))
    .sort()
    .map((f) => `${code}/${f}`)

// The panel is a static SPA. In production the Rust hub serves it and the API from one origin.
// In development, `pnpm dev` proxies /api to a hub running on 127.0.0.1:8790.
export default defineNuxtConfig({
  compatibilityDate: '2026-12-01',
  ssr: false,
  modules: ['@nuxt/ui', '@nuxtjs/i18n'],
  css: ['~/assets/css/main.css'],
  devtools: { enabled: false },
  app: {
    head: {
      title: 'Nexus',
      meta: [
        { name: 'viewport', content: 'width=device-width, initial-scale=1' },
        { name: 'apple-mobile-web-app-title', content: 'Nexus' },
      ],
      // The manifest makes "Add to Home Screen" open Nexus full screen, like an app.
      link: [
        { rel: 'icon', type: 'image/svg+xml', href: '/favicon.svg' },
        { rel: 'apple-touch-icon', href: '/apple-touch-icon.png' },
        { rel: 'manifest', href: '/manifest.webmanifest' },
      ],
    },
  },
  ui: { fonts: false },
  i18n: {
    // One URL per page in every language; the choice is kept in a cookie, first guess from the browser.
    strategy: 'no_prefix',
    defaultLocale: 'en',
    locales: LANGS.map((l) => ({ ...l, files: localeFiles(l.code) })),
    detectBrowserLanguage: { useCookie: true, cookieKey: 'nexus_lang', fallbackLocale: 'en', redirectOn: 'root' },
  },
  icon: {
    serverBundle: false,
    clientBundle: {
      scan: true,
      // Picked at runtime per device kind (app/utils/netIcons.ts), so the scanner can't see them.
      icons: ['router', 'network', 'wifi', 'hard-drive', 'server', 'monitor', 'smartphone', 'printer', 'tv', 'lightbulb', 'cctv', 'box', 'circle-question-mark', 'globe',
        // Monitor types and notification channels (app/composables/useMonitors.ts, MonitorNotifiers.vue).
        'text-search', 'plug', 'radar', 'signpost', 'container', 'activity', 'bell-ring', 'message-circle', 'send', 'bell', 'mail', 'webhook',
        // Device alert kinds (app/composables/useAlerts.ts).
        'cpu', 'memory-stick', 'thermometer', 'wifi-off', 'heart-pulse', 'cog',
        // Icons that plugin packages may name (app/composables/plugins.ts).
        'puzzle', 'clapperboard', 'house', 'refresh-cw', 'play', 'square', 'message-square', 'rotate-ccw', 'power', 'lightbulb', 'blinds', 'sparkles', 'scroll-text', 'archive', 'arrow-up-circle', 'toggle-right', 'circle-play', 'images', 'file-text', 'film', 'music', 'book-open', 'download', 'shield', 'database'].map((i) => `lucide:${i}`),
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
