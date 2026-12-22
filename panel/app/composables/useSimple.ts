/**
 * Simple view: fewer pages in the sidebar and problems explained in plain words. Part of the look
 * saved on the hub. Hidden pages stay reachable (Ctrl+K, links), so nothing gets lost.
 */
export function useSimple() {
  const { doc, load, save } = useDashboard()
  const simple = computed(() => doc.value?.appearance.simple ?? cachedAppearance()?.simple ?? false)
  async function setSimple(on: boolean) {
    const d = doc.value ?? (await load())
    await save({ ...d, appearance: { ...d.appearance, simple: on } })
  }
  return { simple, setSimple }
}
