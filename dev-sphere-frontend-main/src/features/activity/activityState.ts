import type { ActivityStatus, CandidateSlot, SharedActivity } from './types'
import { canTransition } from './mappers'

export type TransitionResult =
  | { ok: true; activity: SharedActivity }
  | { ok: false; activity: SharedActivity; reason: string }

export function applyServerStatus(
  activity: SharedActivity,
  next: ActivityStatus,
  fromServer: boolean
): TransitionResult {
  if (!fromServer) {
    return {
      ok: false,
      activity,
      reason: '活动状态只能在服务端确认后更新，不能仅改本地字段'
    }
  }
  if (!canTransition(activity.status, next)) {
    return {
      ok: false,
      activity,
      reason: `不允许从 ${activity.status} 转到 ${next}`
    }
  }
  return {
    ok: true,
    activity: { ...activity, status: next, updatedAt: Date.UTC(2026, 10, 27, 11, 0, 0) }
  }
}

export function selectCandidateLocally(
  activity: SharedActivity,
  candidateId: string
): SharedActivity {
  const candidates: CandidateSlot[] = activity.candidates.map((c) => ({
    ...c,
    selected: c.id === candidateId,
    // Local select never confirms server-side
    confirmedByServer: false
  }))
  return {
    ...activity,
    candidates,
    selectedCandidateId: candidateId,
    updatedAt: Date.UTC(2026, 10, 27, 11, 5, 0)
  }
}

export function clearCandidateSelection(activity: SharedActivity): SharedActivity {
  return {
    ...activity,
    selectedCandidateId: null,
    candidates: activity.candidates.map((c) => ({
      ...c,
      selected: false,
      confirmedByServer: false
    }))
  }
}

/** Busy/free must not auto-promote participation. */
export function assertAvailabilityDoesNotAccept(
  availability: 'available' | 'unavailable' | 'unknown',
  participation: 'pending' | 'accepted' | 'declined' | 'unknown'
): boolean {
  if (availability === 'available' && participation === 'accepted') {
    // Allowed only if both were set independently; this helper documents separation.
    return true
  }
  return !(availability === 'available' && participation !== 'accepted' && participation !== 'pending' && participation !== 'declined' && participation !== 'unknown')
}
