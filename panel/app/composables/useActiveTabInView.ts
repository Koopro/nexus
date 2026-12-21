/** Scrolls a sideways tab bar so the current tab is visible, e.g. "Volumes" on a phone. */
export function useActiveTabInView(bar: Ref<HTMLElement | null>, changed?: Ref<unknown>) {
  async function reveal() {
    await nextTick()
    const el = bar.value
    const tab = el?.querySelector<HTMLElement>('[aria-current="page"], [role="tab"][aria-selected="true"]')
    if (!el || !tab) return
    const a = el.getBoundingClientRect()
    const b = tab.getBoundingClientRect()
    el.scrollLeft += b.left - a.left - (a.width - b.width) / 2
  }
  // Badges and labels that load late make the bar wider, so look again when its size changes.
  let observer: ResizeObserver | undefined
  onMounted(() => {
    observer = new ResizeObserver(reveal)
    if (bar.value) observer.observe(bar.value)
    if (bar.value?.firstElementChild) observer.observe(bar.value.firstElementChild)
  })
  onBeforeUnmount(() => observer?.disconnect())
  if (changed) watch(changed, reveal)
}
