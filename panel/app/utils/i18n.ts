/**
 * Translation outside of components (utils, composables, toasts). Components use `$t` / `useI18n()`.
 * The i18n plugin hands over its translator at startup; reading through it inside a `computed`
 * re-renders when the language changes, because the locale is reactive.
 */
type Translate = (key: string, params?: Record<string, unknown> | number, plural?: number) => string
type Locale = () => string

let translate: Translate = (key) => key
let currentLocale: Locale = () => 'en'

export function setTranslator(t: Translate, locale: Locale) {
  translate = t
  currentLocale = locale
}

/** Translates `key`. A number as second or third argument picks the plural form ("one | many"). */
export function tr(key: string, params?: Record<string, unknown> | number, plural?: number): string {
  return translate(key, params, plural)
}

/** The active language tag for Intl formatters, e.g. "de-DE". */
export function intlLocale(): string {
  return currentLocale() === 'de' ? 'de-DE' : 'en-US'
}
