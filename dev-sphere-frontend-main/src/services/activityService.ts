import { getPlatform } from '../platform'
import {
  ACTIVITY_FIXTURE_LABEL,
  FIXTURE_ACTIVITIES,
  buildInvitationPreview,
  cloneActivity,
  fixtureDeliverInvitation
} from '../features/activity/fixtureData'
import { applyServerStatus, selectCandidateLocally } from '../features/activity/activityState'
import type {
  CapabilityResult,
  InvitationDeliveryResult,
  InvitationPreview,
  SharedActivity
} from '../features/activity/types'
import type { ActivityDraft } from '../features/agent/types'
import { noteInvitationSendAttempt } from './agentService'

function fixtureCap<T>(data: T): CapabilityResult<T> {
  return { status: 'fixture', source: 'fixture', data, label: ACTIVITY_FIXTURE_LABEL }
}

function unsupported<T>(reason: string): CapabilityResult<T> {
  return { status: 'unsupported', source: 'unsupported', reason }
}

function unavailable<T>(reason: string): CapabilityResult<T> {
  return { status: 'unavailable', source: 'unavailable', reason }
}

function isFixture(): boolean {
  return getPlatform().kind === 'fixture'
}

let activityState: Record<string, SharedActivity> = Object.fromEntries(
  Object.entries(FIXTURE_ACTIVITIES).map(([k, v]) => [k, cloneActivity(v)])
)

export function resetActivityServiceState(): void {
  activityState = Object.fromEntries(
    Object.entries(FIXTURE_ACTIVITIES).map(([k, v]) => [k, cloneActivity(v)])
  )
}

export async function getActivity(activityId: string): Promise<CapabilityResult<SharedActivity>> {
  if (!isFixture()) return unsupported('活动服务尚未接入。')
  const found = activityState[activityId]
  if (!found) return unavailable('未找到活动')
  return fixtureCap(cloneActivity(found))
}

export async function createActivityFromDraft(
  draft: ActivityDraft
): Promise<CapabilityResult<SharedActivity>> {
  if (!isFixture()) {
    return unsupported('创建共享活动服务尚未接入；不会伪造真实创建成功。')
  }
  const id = `act-fixture-${draft.id}`
  const activity: SharedActivity = {
    id,
    threadId: draft.threadId,
    draftId: draft.id,
    title: draft.snapshot.title,
    purpose: draft.snapshot.purpose,
    format: draft.snapshot.format,
    durationLabel: draft.snapshot.durationLabel,
    timezone: 'Asia/Shanghai（北京时间 UTC+8）',
    status: 'preparing',
    source: 'fixture',
    updatedAt: Date.UTC(2026, 10, 27, 10, 30, 0),
    selectedCandidateId: draft.snapshot.candidateTimes[0]?.id ?? null,
    participants: draft.snapshot.participants.map((p, index) => ({
      id: p.id,
      userId: p.id.replace(/^p-/, ''),
      name: p.name,
      role: index === 0 ? '发起人' : '参与者',
      avatarUrl: '',
      participation: index === 0 ? 'accepted' : 'pending',
      availability: 'unknown',
      availabilitySource: 'unknown',
      checkedAt: null,
      canReadInvite: true,
      canSendInvite: index === 0
    })),
    candidates: draft.snapshot.candidateTimes.map((c, index) => ({
      id: c.id,
      startAt: c.startAt,
      endAt: c.endAt,
      timezone: c.timezone,
      label: c.label,
      availableCount: 0,
      participantTotal: draft.snapshot.participants.length,
      selected: index === 0,
      confirmedByServer: false,
      feedback: [],
      updatedAt: '2026-11-27 10:30',
      source: 'fixture' as const
    }))
  }
  activityState[id] = activity
  return fixtureCap(cloneActivity(activity))
}

export async function selectCandidate(
  activityId: string,
  candidateId: string
): Promise<CapabilityResult<SharedActivity>> {
  if (!isFixture()) return unsupported('候选时间服务尚未接入。')
  const current = activityState[activityId]
  if (!current) return unavailable('未找到活动')
  if (!current.candidates.some((c) => c.id === candidateId)) {
    return unavailable('候选时间不存在')
  }
  const next = selectCandidateLocally(current, candidateId)
  activityState[activityId] = next
  return fixtureCap(cloneActivity(next))
}

export async function previewInvitation(
  activityId: string,
  candidateId: string
): Promise<CapabilityResult<InvitationPreview>> {
  if (!isFixture()) return unsupported('邀请预览服务尚未接入。')
  const current = activityState[activityId]
  if (!current) return unavailable('未找到活动')
  const preview = buildInvitationPreview(current, candidateId)
  if (!preview) return unavailable('请先选择有效候选时间')
  // Preview must never call send
  return fixtureCap(preview)
}

export async function sendInvitation(
  preview: InvitationPreview
): Promise<CapabilityResult<InvitationDeliveryResult>> {
  noteInvitationSendAttempt()
  if (!isFixture()) {
    return unsupported('邀请投递服务尚未接入；不会调用看似真实的发送 API。')
  }
  if (preview.status !== 'preview' && preview.status !== 'failed') {
    return unavailable('当前预览状态不可发送')
  }
  const result = fixtureDeliverInvitation(preview)
  const activity = activityState[preview.activityId]
  if (activity) {
    const transition = applyServerStatus(activity, 'pending-confirmation', true)
    if (transition.ok) {
      activityState[preview.activityId] = transition.activity
    }
  }
  return fixtureCap(result)
}

export async function confirmActivity(
  activityId: string
): Promise<CapabilityResult<SharedActivity>> {
  if (!isFixture()) return unsupported('活动确认服务尚未接入。')
  const current = activityState[activityId]
  if (!current) return unavailable('未找到活动')
  const transition = applyServerStatus(current, 'confirmed', true)
  if (!transition.ok) return unavailable(transition.reason)
  activityState[activityId] = transition.activity
  return fixtureCap(cloneActivity(transition.activity))
}
