/** Read-only stack log client bounds. These logs are never written to browser storage. */
export const stackLogLimits = { sources: 4, options: 32, lines: 400, line: 2048, frame: 8192 } as const
const composeName = /^[a-z0-9][a-z0-9_-]{0,62}$/
const containerName = /^[A-Za-z0-9][A-Za-z0-9_.-]{0,127}$/
const fullId = /^[a-f0-9]{64}$/

type Container = { id: string; name: string; service: string; state: string }
export type StackLogSource = { id: string; name: string; service: string }
export type StackLogLine = { text: string; clipped: boolean }

export function stackLogSources(project: string, stack: { name: string; containers: Container[] } | null): StackLogSource[] {
  if (!composeName.test(project) || stack?.name !== project || !Array.isArray(stack.containers)) return []
  const seen = new Set<string>()
  const rows: StackLogSource[] = []
  for (const row of stack.containers) {
    if (row.state !== 'running' || !fullId.test(row.id) || !composeName.test(row.service) || seen.has(row.id)) continue
    seen.add(row.id)
    rows.push({ id: row.id, name: containerName.test(row.name) ? row.name : row.id.slice(0, 12), service: row.service })
    if (rows.length >= stackLogLimits.options) break
  }
  return rows
}

export function selectStackLogs(sources: StackLogSource[], selection: string[]): StackLogSource[] | null {
  if (!selection.length || selection.length > stackLogLimits.sources || new Set(selection).size !== selection.length) return null
  const allowed = new Map(sources.filter(s => fullId.test(s.id)).map(s => [s.id, s]))
  const picked = selection.map(id => allowed.get(id))
  return picked.every((s): s is StackLogSource => !!s) ? picked : null
}

// Render only text, not ANSI instructions or direction overrides that could disguise the source.
function cleanLine(text: string): string {
  return text.replace(/\x1b\[[0-?]*[ -/]*[@-~]/g, '')
    .replace(/\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)/g, '')
    .replace(/[\x00-\x08\x0b-\x1f\x7f-\x9f\u202a-\u202e\u2066-\u2069]/g, '')
}

export class StackLogDecoder {
  private decoder = new TextDecoder()
  private rest = ''
  private clipped = false

  read(chunk: ArrayBuffer): StackLogLine[] {
    if (chunk.byteLength > stackLogLimits.frame) {
      this.discard()
      return [{ text: '', clipped: true }]
    }
    return this.append(this.decoder.decode(chunk, { stream: true }))
  }

  finish(): StackLogLine[] {
    const complete = this.append(this.decoder.decode())
    if (this.rest || this.clipped) complete.push(this.line())
    this.discard()
    return complete
  }

  discard() {
    this.decoder = new TextDecoder()
    this.rest = ''
    this.clipped = false
  }

  private line(): StackLogLine {
    return { text: cleanLine(this.rest.replace(/\r$/, '')), clipped: this.clipped }
  }

  private append(text: string): StackLogLine[] {
    const lines: StackLogLine[] = []
    let begin = 0
    // Do not allocate a row for each of the potentially thousands of newlines in
    // a frame. Reserve one clipped marker if a dense frame loses its older lines.
    let cursor = text.length
    let boundary = 0
    for (let count = 0; count <= stackLogLimits.lines && cursor > 0; count++) {
      const newline = text.lastIndexOf('\n', cursor - 1)
      if (newline < 0) break
      cursor = newline
      if (count === stackLogLimits.lines - 1) boundary = newline + 1
      if (count === stackLogLimits.lines) {
        this.rest = ''
        this.clipped = false
        begin = boundary
        lines.push({ text: '', clipped: true })
      }
    }
    for (let start = begin; start <= text.length;) {
      const newline = text.indexOf('\n', start)
      const end = newline < 0 ? text.length : newline
      const limit = stackLogLimits.line - this.rest.length
      this.rest += text.slice(start, Math.min(end, start + limit))
      this.clipped ||= end - start > limit
      if (newline < 0) break
      lines.push(this.line())
      this.rest = ''
      this.clipped = false
      start = newline + 1
    }
    return lines
  }
}

export function appendStackLogBuffer<T>(existing: T[], lines: T[]): T[] {
  if (lines.length >= stackLogLimits.lines) return lines.slice(-stackLogLimits.lines)
  return [...existing.slice(Math.max(0, existing.length + lines.length - stackLogLimits.lines)), ...lines]
}
