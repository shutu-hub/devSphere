/** Activity / scheduling / invitation types. IDs are always strings. */

import type { ActivityId, CandidateId, CapabilityResult, CapabilitySource, InvitationId, ParticipantId } from '../agent/types'

export type { ActivityId, CandidateId, CapabilityResult, CapabilitySource, InvitationId, ParticipantId }

export type ActivityStatus =
  | 'draft'
  | 'preparing'
  | 'pending-confirmation'
  | 'confirmed'
  | 'finished'
  | 'cancelled'

export type Availability = 'available' | 'unavailable' | 'unknown'
export type Participation = 'pending' | 'accepted' | 'declined' | 'unknown'
export type AvailabilitySource = 'self' | 'authorized-agent' | 'manual' | 'unknown'
export type InvitationStatus = 'not-created' | 'preview' | 'sending' | 'sent' | 'failed' | 'unsupported'

export interface ActivityParticipant {
  id: ParticipantId
  userId: string
  name: string
  role: string
  avatarUrl: string
  participation: Participation
  availability: Availability
  availabilitySource: AvailabilitySource
  checkedAt: string | null
  canReadInvite: boolean
  canSendInvite: boolean
}

export interface CandidateFeedback {
  participantId: ParticipantId
  availability: Availability
  source: AvailabilitySource
}

export interface CandidateSlot {
  id: CandidateId
  startAt: string
  endAt: string
  timezone: string
  label: string
  availableCount: number
  participantTotal: number
  selected: boolean
  confirmedByServer: boolean
  feedback: CandidateFeedback[]
  updatedAt: string
  source: CapabilitySource
}

export interface SharedActivity {
  id: ActivityId
  threadId: string
  draftId: string | null
  title: string
  purpose: string
  format: string
  durationLabel: string
  timezone: string
  status: ActivityStatus
  participants: ActivityParticipant[]
  candidates: CandidateSlot[]
  selectedCandidateId: CandidateId | null
  source: CapabilitySource
  updatedAt: number
}

export interface InvitationPreview {
  id: InvitationId
  activityId: ActivityId
  candidateId: CandidateId
  recipients: { id: string; name: string }[]
  title: string
  timeLabel: string
  timezone: string
  body: string
  fieldScope: string[]
  status: InvitationStatus
  source: CapabilitySource
  label?: string
}

export interface InvitationDeliveryResult {
  invitationId: InvitationId
  status: InvitationStatus
  deliveredCount: number
  failedCount: number
  message: string
  source: CapabilitySource
  actuallySent: boolean
}
