/** Puts the saved accent color and corners on before the first paint of the panel. */
export default defineNuxtPlugin(() => {
  const a = cachedAppearance()
  if (a) applyAppearance(a)
})
