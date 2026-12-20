export const LOCAL_LETTER_ICON = 'local:letter'
const PREVIEW_LIMIT = 48
export const HOMEPAGE_SELECTION_LIMIT = 24
const unsafeText = /[\p{Cc}\u061c\u200e\u200f\u202a-\u202e\u2066-\u2069]/u
const unsafeLink = /[\p{Cc}\s\\?#{}]/u

interface PreviewRow { name: string; href: string; group: string | null }
const byteLength = (text: string) => new TextEncoder().encode(text).length

function label(raw: unknown) {
  if (typeof raw !== 'string' || unsafeText.test(raw)) return null
  const text = raw.trim()
  return text && byteLength(text) <= 96 ? text : null
}

function webLink(raw: unknown) {
  if (typeof raw !== 'string' || byteLength(raw) > 1024 || unsafeLink.test(raw)) return null
  const authority = raw.match(/^https?:\/\/([^/]+)/)?.[1]
  if (!authority || /[@%]/.test(authority)) return null
  try {
    const url = new URL(raw)
    if (!['http:', 'https:'].includes(url.protocol) || !url.hostname || url.username || url.password || url.search || url.hash
      || byteLength(url.href) > 1024) return null
    return url.href
  } catch { return null }
}

export function homepagePreview(raw: unknown, existingUrls: string[]) {
  const existing = new Set(existingUrls.flatMap(href => {
    const clean = webLink(href)
    return clean ? [clean] : []
  }))
  const source = raw && typeof raw === 'object' ? raw as Record<string, unknown> : null
  const list = Array.isArray(source?.items) ? source.items : []
  const items = list.slice(0, PREVIEW_LIMIT).flatMap((raw): PreviewRow[] => {
    if (!raw || typeof raw !== 'object') return []
    const row = raw as Record<string, unknown>
    const name = label(row.name)
    const href = webLink(row.href)
    if (!name || !href || existing.has(href)) return []
    existing.add(href)
    return [{ name, href, group: label(row.group) }]
  })
  return { items, limited: source?.limited === true || list.length > PREVIEW_LIMIT }
}

export function homepageWidgets(items: PreviewRow[], selected: Set<string>) {
  // Deliberately do not spread row properties: nothing beyond name and URL survives import.
  return items.filter(row => selected.has(row.href)).slice(0, HOMEPAGE_SELECTION_LIMIT).map(({ name, href }) => ({
    name, url: href, icon: LOCAL_LETTER_ICON, ping: false,
  }))
}
