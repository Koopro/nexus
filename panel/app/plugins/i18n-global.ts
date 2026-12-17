import { setTranslator } from '~/utils/i18n'

export default defineNuxtPlugin({
  name: 'nexus-i18n-global',
  dependsOn: ['i18n:plugin'],
  setup(nuxtApp) {
    const i18n = nuxtApp.$i18n
    setTranslator(
      (key, params, plural) =>
        typeof params === 'number'
          ? i18n.t(key, params)
          : plural != null
            ? i18n.t(key, params ?? {}, plural)
            : i18n.t(key, params ?? {}),
      () => i18n.locale.value,
    )
    // Screen readers and the browser's own translator should know the page language.
    watchEffect(() => {
      document.documentElement.lang = i18n.locale.value
    })
  },
})
