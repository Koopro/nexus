import { h, type FunctionalComponent, type VNodeChild } from 'vue'
import type { NoteBlock, NoteInline } from '~/utils/releaseNotes'

const inline = (parts: NoteInline[]): VNodeChild[] =>
  parts.map((p) => {
    if (typeof p === 'string') return p
    if (p.type === 'code') return h('code', { class: 'rounded bg-accented/60 px-1 py-0.5 font-mono text-[0.85em]' }, p.text)
    if (p.type === 'link')
      return h('a', { href: p.href, title: p.href, target: '_blank', rel: 'noopener noreferrer', class: 'text-primary underline underline-offset-2' }, inline(p.children))
    return h(p.type, p.type === 'strong' ? { class: 'font-semibold text-highlighted' } : null, inline(p.children))
  })

const block = (b: NoteBlock): VNodeChild => {
  switch (b.type) {
    case 'heading':
      // The page already has an h1 and h2, so the notes start below them.
      return h(`h${Math.min(b.level + 2, 6)}`, { class: ['font-semibold text-highlighted not-first:pt-2', b.level < 3 && 'text-base'] }, inline(b.children))
    case 'paragraph':
      return h('p', inline(b.children))
    case 'list':
      return h(
        b.ordered ? 'ol' : 'ul',
        { class: ['space-y-1.5 pl-5 marker:text-muted', b.ordered ? 'list-decimal' : 'list-disc'], start: b.ordered && b.start !== 1 ? b.start : undefined },
        b.items.map((item) => h('li', { class: 'space-y-1.5' }, item.map(block))),
      )
    case 'quote':
      return h('blockquote', { class: 'space-y-2 border-l-2 border-accented pl-3 text-muted' }, b.children.map(block))
    case 'code':
      return h('pre', { class: 'overflow-x-auto rounded-md bg-accented/60 p-2 font-mono text-xs' }, b.text)
    case 'rule':
      return h('hr', { class: 'border-default' })
  }
}

/** Release notes with their formatting. Builds text nodes only, never HTML from the notes. */
const ReleaseNotes: FunctionalComponent<{ text: string }> = (props) =>
  h('div', { class: 'space-y-3 text-sm leading-relaxed wrap-anywhere' }, parseReleaseNotes(props.text).map(block))
ReleaseNotes.props = ['text']

export default ReleaseNotes
