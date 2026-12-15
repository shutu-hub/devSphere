import type { ActivityDraft, AgentMessage, DraftSnapshot, StructuredSuggestion } from './types'

const SAFE_ID = /^[A-Za-z0-9_.:-]{1,128}$/

export function asStringId(value: unknown): string | null {
  if (typeof value === 'string' && SAFE_ID.test(value)) return value
  if (typeof value === 'number' && Number.isSafeInteger(value)) return String(value)
  if (typeof value === 'bigint') {
    const asNumber = Number(value)
    if (Number.isSafeInteger(asNumber)) return String(asNumber)
    return null
  }
  return null
}

export function suggestionToSnapshot(suggestion: StructuredSuggestion): Partial<DraftSnapshot> {
  const fieldMap = Object.fromEntries(suggestion.fields.map((f) => [f.key, f.value]))
  const section = (heading: string) =>
    suggestion.bodySections.find((s) => s.heading === heading)?.content ?? ''
  return {
    title: suggestion.title,
    purpose: section('这次想聊什么') || suggestion.summary,
    agenda: section('讨论大纲'),
    preparations: section('会前准备'),
    activityType: fieldMap.activityType ?? '',
    format: fieldMap.format ?? '',
    durationLabel: fieldMap.durationLabel ?? '',
    timeNote: fieldMap.timeNote ?? '',
    body: section('这次想聊什么') || suggestion.summary
  }
}

export function applySuggestionToDraft(draft: ActivityDraft, suggestion: StructuredSuggestion): ActivityDraft {
  const patch = suggestionToSnapshot(suggestion)
  return {
    ...draft,
    dirty: true,
    status: draft.status === 'saved' ? 'draft' : draft.status,
    updatedAt: Date.UTC(2026, 10, 27, 9, 30, 0),
    snapshot: {
      ...draft.snapshot,
      ...patch,
      title: patch.title ?? draft.snapshot.title
    }
  }
}

export function isDraftEqual(a: DraftSnapshot, b: DraftSnapshot): boolean {
  return JSON.stringify(a) === JSON.stringify(b)
}

export function sanitizeAgentMessage(raw: Record<string, unknown>): AgentMessage | null {
  const id = asStringId(raw.id)
  const threadId = asStringId(raw.threadId)
  if (!id || !threadId) return null
  if (raw.role !== 'user' && raw.role !== 'agent' && raw.role !== 'system') return null
  if (typeof raw.text !== 'string') return null
  return {
    id,
    threadId,
    role: raw.role,
    text: raw.text,
    createdAt: typeof raw.createdAt === 'number' ? raw.createdAt : 0,
    pending: Boolean(raw.pending),
    source: raw.source === 'fixture' || raw.source === 'service' ? raw.source : undefined
  }
}
