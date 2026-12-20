export interface RunbookLink { label: string; url: string }
export interface RunbookDraft { instructions: string; steps: string[]; links: RunbookLink[] }
export interface Runbook extends RunbookDraft { revision: string }

export const runbookLimits = { instructions: 1600, steps: 10, step: 220, links: 6, label: 80, url: 512 } as const
const encoder = new TextEncoder()

function validText(value: string, limit: number, multiline = false) {
  const text = multiline ? value.replaceAll('\n', '') : value
  return encoder.encode(value).length <= limit && !/\p{Cc}/u.test(text)
}

// Never pass an invalid URL to href, even if a stored response was edited out of band.
export function runbookUrl(value: string): URL | null {
  if (encoder.encode(value).length > runbookLimits.url || /[\s\p{White_Space}\p{Cc}\\]/u.test(value)) return null
  const [, authority] = /^https?:\/\/([^/?#]+)/.exec(value) ?? []
  if (!authority || authority.includes('@')) return null
  try {
    const url = new URL(value)
    return (url.protocol === 'https:' || url.protocol === 'http:') && url.hostname && !url.username && !url.password ? url : null
  } catch {
    return null
  }
}

export function validRunbookDraft(draft: RunbookDraft) {
  const limits = runbookLimits
  return validText(draft.instructions, limits.instructions, true)
    && draft.steps.length <= limits.steps
    && draft.steps.every(step => step.trim() && validText(step, limits.step))
    && draft.links.length <= limits.links
    && draft.links.every(link => link.label.trim() && validText(link.label, limits.label) && runbookUrl(link.url))
}
