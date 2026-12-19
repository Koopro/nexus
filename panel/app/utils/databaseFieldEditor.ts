export type EditorDraft = { mode: 'text' | 'boolean' | 'json'; text: string; checked: boolean }

export type RecordRow = { key: string | null; id: string | null; fields: Record<string, string> }

/** Match the existing single-field API's scalar and UTF-8 byte restrictions. */
export function editableValue(raw: string, mongo: boolean): boolean {
  if (typeof raw !== 'string' || new TextEncoder().encode(raw).length > 4096) return false
  try {
    const value: unknown = JSON.parse(raw)
    if (value === null || typeof value !== 'object') return true
    if (!mongo || Array.isArray(value)) return false
    const entries = Object.entries(value)
    if (entries.length !== 1) return false
    const [name, number] = entries[0]!
    return /^\$number(?:Int|Long|Double|Decimal)$/.test(name)
      && typeof number === 'string' && number.length < 128 && number === number.trim() && /^[0-9+\-.eE]*$/.test(number)
  } catch {
    return false
  }
}

export function draftFor(raw: string, mongo: boolean): EditorDraft | null {
  if (!editableValue(raw, mongo)) return null
  const parsed: unknown = JSON.parse(raw)
  if (typeof parsed === 'string') return { mode: 'text', text: parsed, checked: false }
  if (typeof parsed === 'boolean') return { mode: 'boolean', text: '', checked: parsed }
  // SQL and extended Mongo numbers may exceed JS precision. Keep their original text.
  return { mode: 'json', text: raw, checked: false }
}

export function encodedDraft(draft: EditorDraft, mongo: boolean): string | null {
  const raw = draft.mode === 'text' ? JSON.stringify(draft.text)
    : draft.mode === 'boolean' ? String(draft.checked) : draft.text.trim()
  return editableValue(raw, mongo) ? raw : null
}

export function changedFrom(raw: string, before: string): boolean {
  if (raw === before) return false
  // Compare decoded strings only; converting numbers via JS Number can round distinct values.
  const next: unknown = JSON.parse(raw)
  return typeof next !== 'string' || next !== JSON.parse(before)
}

export function matchingField(rows: RecordRow[], identity: Pick<RecordRow, 'key' | 'id'>, field: string, mongo: boolean): string | null {
  const match = rows.find(row => row.key === identity.key && row.id === identity.id)
  if (!match || !Object.hasOwn(match.fields, field)) return null
  const raw = match.fields[field]!
  return editableValue(raw, mongo) ? raw : null
}
