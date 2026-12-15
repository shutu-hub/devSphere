/** Private Agent / draft types. IDs are always strings. */

export type CapabilitySource = 'fixture' | 'service' | 'unavailable' | 'unsupported'

export type CapabilityResult<T> =
  | { status: 'available'; source: 'service'; data: T }
  | { status: 'fixture'; source: 'fixture'; data: T; label: string }
  | { status: 'unavailable' | 'unsupported'; source: 'unavailable' | 'unsupported'; reason: string }

export type AgentThreadId = string
export type DraftId = string
export type DraftVersionId = string
export type ActivityId = string
export type ParticipantId = string
export type CandidateId = string
export type InvitationId = string
export type AgentMessageId = string

export type DraftStatus = 'draft' | 'saving' | 'saved' | 'conflict' | 'failed'
export type AgentReplyStatus = 'idle' | 'loading' | 'streaming' | 'ready' | 'error' | 'stopped'

export type AgentAuthScope =
  | 'one-shot-read'
  | 'long-term-memory'
  | 'availability-query'
  | 'send-invitation'

export interface AgentAuthorization {
  scope: AgentAuthScope
  granted: boolean
  label: string
  source: CapabilitySource
}

export interface StructuredSuggestionField {
  key: string
  label: string
  value: string
}

export interface StructuredSuggestion {
  id: string
  title: string
  summary: string
  fields: StructuredSuggestionField[]
  bodySections: { heading: string; content: string }[]
  sourceLabel: string
}

export type AgentMessageRole = 'user' | 'agent' | 'system'

export interface AgentMessage {
  id: AgentMessageId
  threadId: AgentThreadId
  role: AgentMessageRole
  text: string
  createdAt: number
  pending?: boolean
  suggestion?: StructuredSuggestion
  source?: CapabilitySource
}

export interface DraftParticipant {
  id: ParticipantId
  name: string
  role?: string
}

export interface DraftCandidateSummary {
  id: CandidateId
  label: string
  startAt: string
  endAt: string
  timezone: string
}

export interface DraftVersion {
  id: DraftVersionId
  draftId: DraftId
  createdAt: number
  createdBy: string
  summary: string
  snapshot: DraftSnapshot
}

export interface DraftSnapshot {
  title: string
  purpose: string
  agenda: string
  preparations: string
  activityType: string
  format: string
  durationLabel: string
  timeNote: string
  body: string
  participants: DraftParticipant[]
  candidateTimes: DraftCandidateSummary[]
}

export interface ActivityDraft {
  id: DraftId
  threadId: AgentThreadId
  status: DraftStatus
  currentVersionId: DraftVersionId | null
  versions: DraftVersion[]
  dirty: boolean
  source: CapabilitySource
  updatedAt: number
  snapshot: DraftSnapshot
}

export interface AgentThread {
  id: AgentThreadId
  title: string
  updatedAt: number
  preview: string
  draftIds: DraftId[]
  pendingConfirmationCount: number
}

export interface AgentWorkbenchSnapshot {
  threads: AgentThread[]
  drafts: ActivityDraft[]
  messagesByThread: Record<AgentThreadId, AgentMessage[]>
  authorizations: AgentAuthorization[]
  draftCount: number
  pendingCount: number
}

export interface AgentReplyResult {
  messages: AgentMessage[]
  suggestion?: StructuredSuggestion
}
