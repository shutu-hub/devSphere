import type {
  ActivityStatus,
  Availability,
  Participation,
  SharedActivity
} from './types'
import { asStringId } from '../agent/mappers'

const ACTIVITY_STATUSES: ActivityStatus[] = [
  'draft',
  'preparing',
  'pending-confirmation',
  'confirmed',
  'finished',
  'cancelled'
]

export function asActivityId(value: unknown): string | null {
  return asStringId(value)
}

export function isValidActivityStatus(value: unknown): value is ActivityStatus {
  return typeof value === 'string' && ACTIVITY_STATUSES.includes(value as ActivityStatus)
}

/** Availability never implies participation. */
export function availabilityLabel(value: Availability): string {
  switch (value) {
    case 'available':
      return '忙闲：可用'
    case 'unavailable':
      return '忙闲：不可用'
    default:
      return '忙闲：未知'
  }
}

export function participationLabel(value: Participation): string {
  switch (value) {
    case 'accepted':
      return '参加：已接受'
    case 'declined':
      return '参加：已拒绝'
    case 'pending':
      return '参加：待确认'
    default:
      return '参加：未知'
  }
}

export function canTransition(from: ActivityStatus, to: ActivityStatus): boolean {
  if (from === to) return true
  if (to === 'cancelled') {
    return from === 'draft' || from === 'preparing' || from === 'pending-confirmation'
  }
  const order: ActivityStatus[] = ['draft', 'preparing', 'pending-confirmation', 'confirmed', 'finished']
  const fromIdx = order.indexOf(from)
  const toIdx = order.indexOf(to)
  if (fromIdx < 0 || toIdx < 0) return false
  return toIdx === fromIdx + 1
}

export function countAccepted(activity: SharedActivity): number {
  return activity.participants.filter((p) => p.participation === 'accepted').length
}

export function selectedAvailabilitySummary(activity: SharedActivity): string {
  const selected = activity.candidates.find((c) => c.id === activity.selectedCandidateId)
  if (!selected) return '尚未选择候选时间'
  return `${selected.availableCount}/${selected.participantTotal} 可用（忙闲结果，不等于已确认参加）`
}

export function whitelistActivityFields(raw: Record<string, unknown>): Partial<SharedActivity> {
  const out: Partial<SharedActivity> = {}
  const id = asActivityId(raw.id)
  if (id) out.id = id
  if (typeof raw.title === 'string') out.title = raw.title
  if (typeof raw.purpose === 'string') out.purpose = raw.purpose
  if (typeof raw.format === 'string') out.format = raw.format
  if (typeof raw.durationLabel === 'string') out.durationLabel = raw.durationLabel
  if (typeof raw.timezone === 'string') out.timezone = raw.timezone
  if (isValidActivityStatus(raw.status)) out.status = raw.status
  return out
}
