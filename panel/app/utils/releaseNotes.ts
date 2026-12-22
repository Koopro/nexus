/**
 * Reads the Markdown that release notes use into plain data, which ReleaseNotes.ts shows with text
 * bindings. The notes come from GitHub, so nothing here produces HTML: tags stay visible text,
 * images become their description, and only https links can be clicked.
 */
export type NoteInline =
  | string
  | { type: 'strong' | 'em'; children: NoteInline[] }
  | { type: 'code'; text: string }
  | { type: 'link'; href: string; children: NoteInline[] }

export type NoteBlock =
  | { type: 'heading'; level: number; children: NoteInline[] }
  | { type: 'paragraph'; children: NoteInline[] }
  | { type: 'list'; ordered: boolean; start: number; items: NoteBlock[][] }
  | { type: 'quote'; children: NoteBlock[] }
  | { type: 'code'; text: string }
  | { type: 'rule' }

// Notes nested deeper than this are shown as plain text instead of recursing further.
const MAX_DEPTH = 6

const FENCE = /^ {0,3}(`{3,}|~{3,})/
const HEADING = /^ {0,3}(#{1,6})[ \t]+(.*)$/
const RULE = /^ {0,3}([-*_])(?:[ \t]*\1){2,}[ \t]*$/
const QUOTE = /^ {0,3}> ?/
const ITEM = /^( *)([-*+]|\d{1,9}[.)])( +)(?=\S)/

export function parseReleaseNotes(text: string): NoteBlock[] {
  const clean = text
    .replace(/\r\n?/g, '\n')
    .replace(/<!--[\s\S]*?-->/g, '')
    // Characters that reorder text could make a link or command read differently than it is.
    .replace(/[\u202A-\u202E\u2066-\u2069]/g, '')
    .replace(/\t/g, '    ')
  return blocks(clean.split('\n'), 0)
}

const startsBlock = (line: string) =>
  FENCE.test(line) || HEADING.test(line) || RULE.test(line) || QUOTE.test(line) || ITEM.test(line)
const indentOf = (line: string) => line.length - line.trimStart().length

function blocks(lines: string[], depth: number): NoteBlock[] {
  if (depth > MAX_DEPTH) {
    const rest = lines.join(' ').trim()
    return rest ? [{ type: 'paragraph', children: [rest] }] : []
  }
  const out: NoteBlock[] = []
  let i = 0
  while (i < lines.length) {
    const line = lines[i]!
    if (!line.trim()) {
      i++
      continue
    }

    const fence = FENCE.exec(line)?.[1]
    if (fence) {
      const code: string[] = []
      for (i++; i < lines.length; i++) {
        const end = lines[i]!.trim()
        if (end.startsWith(fence) && !end.replaceAll(fence[0]!, '')) break
        code.push(lines[i]!)
      }
      i++
      out.push({ type: 'code', text: code.join('\n') })
      continue
    }

    const heading = HEADING.exec(line)
    if (heading) {
      out.push({ type: 'heading', level: heading[1]!.length, children: inline(heading[2]!.replace(/ +#+ *$/, '').trim(), 0) })
      i++
      continue
    }

    if (RULE.test(line)) {
      out.push({ type: 'rule' })
      i++
      continue
    }

    if (QUOTE.test(line)) {
      const quoted: string[] = []
      for (; i < lines.length && QUOTE.test(lines[i]!); i++) quoted.push(lines[i]!.replace(QUOTE, ''))
      out.push({ type: 'quote', children: blocks(quoted, depth + 1) })
      continue
    }

    const first = ITEM.exec(line)
    if (first) {
      const kind = first[2]!.slice(-1)
      const list: NoteBlock = { type: 'list', ordered: /\d/.test(first[2]!), start: Number.parseInt(first[2]!) || 1, items: [] }
      while (i < lines.length) {
        const m = RULE.test(lines[i]!) ? null : ITEM.exec(lines[i]!)
        if (!m || m[2]!.slice(-1) !== kind) break
        const width = m[0].length
        const item = [lines[i]!.slice(width)]
        for (i++; i < lines.length; i++) {
          const next = lines[i]!
          if (!next.trim()) item.push('')
          else if (indentOf(next) >= width) item.push(next.slice(width))
          // Indented less than the text but more than the bullet: a sloppy sub-list still belongs here.
          else if (ITEM.test(next) ? indentOf(next) > m[1]!.length : lines[i - 1]!.trim() && !startsBlock(next)) item.push(next.trimStart())
          else break
        }
        list.items.push(blocks(item, depth + 1))
      }
      out.push(list)
      continue
    }

    const text = [line.trim()]
    for (i++; i < lines.length && lines[i]!.trim() && !startsBlock(lines[i]!); i++) text.push(lines[i]!.trim())
    out.push({ type: 'paragraph', children: inline(text.join(' '), 0) })
  }
  return out
}

const INLINE = new RegExp(
  [
    /\\([!-/:-@[-`{-~])/, // 1: escaped character
    /(?<!`)(`+)(?!`)(.+?)(?<!`)\2(?!`)/, // 2, 3: code
    /(!?)\[((?:\\.|[^\\\]])*)\]\( *<?([^\s()<>]*(?:\([^\s()<>]*\)[^\s()<>]*)?)>?(?: +"[^"]*")? *\)/, // 4-6: image or link
    /<?(https:\/\/[^\s<>`]+)>?/, // 7: bare address
    /\*\*(\S|\S.*?\S)\*\*(?!\*)/, // 8: bold
    /(?<!\w)__(\S|\S.*?\S)__(?!\w)/, // 9: bold
    /\*([^\s*]|[^\s*].*?[^\s*])\*(?!\*)/, // 10: italic
    /(?<!\w)_([^\s_]|[^\s_].*?[^\s_])_(?!\w)/, // 11: italic
  ]
    .map((r) => r.source)
    .join('|'),
  'g',
)

function inline(text: string, depth: number, inLink = false): NoteInline[] {
  if (depth > MAX_DEPTH) return [text]
  const out: NoteInline[] = []
  const push = (part: NoteInline) => {
    if (typeof part === 'string' && typeof out.at(-1) === 'string') out[out.length - 1] += part
    else if (part !== '') out.push(part)
  }
  let last = 0
  for (const m of text.matchAll(INLINE)) {
    push(text.slice(last, m.index))
    last = m.index + m[0].length
    if (m[1] !== undefined) push(m[1])
    else if (m[2]) push({ type: 'code', text: m[3]!.replace(/^ (.*\S.*) $/, '$1') })
    else if (m[5] !== undefined) {
      const href = m[4] || inLink ? null : safeLink(m[6]!)
      const children = inline(m[5], depth + 1, true)
      if (href) push({ type: 'link', href, children: children.length ? children : [href] })
      else children.forEach(push)
    } else if (m[7]) {
      // A full stop, comma or emphasis mark after an address is not part of it.
      let address = m[7].replace(/[.,;:!?'"*_~]+$/, '')
      if (address.endsWith(')') && !address.includes('(')) address = address.replace(/\)+[.,;:!?'"*_~]*$/, '')
      const href = inLink ? null : safeLink(address)
      push(href ? { type: 'link', href, children: [address] } : address)
      if (!m[0].startsWith('<')) last = m.index + address.length
    } else if (m[8] ?? m[9]) push({ type: 'strong', children: inline((m[8] ?? m[9])!, depth + 1, inLink) })
    else push({ type: 'em', children: inline((m[10] ?? m[11])!, depth + 1, inLink) })
  }
  push(text.slice(last))
  return out
}

/** The address when it is a plain https one, otherwise null and the text is shown without a link. */
function safeLink(address: string): string | null {
  if (!/^https:\/\//i.test(address)) return null
  try {
    const url = new URL(address)
    return url.protocol === 'https:' && !url.username && !url.password ? url.href : null
  } catch {
    return null
  }
}
