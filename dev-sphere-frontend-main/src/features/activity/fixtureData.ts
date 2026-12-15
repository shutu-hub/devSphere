import type {
  InvitationDeliveryResult,
  InvitationPreview,
  SharedActivity
} from './types'

const FIXED_TS = Date.UTC(2026, 10, 27, 10, 0, 0)

export const ACTIVITY_FIXTURE_LABEL = '演示数据'

const AVATAR = (name: string) =>
  `data:image/svg+xml,${encodeURIComponent(
    `<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64"><rect width="64" height="64" rx="32" fill="#dfe8f8"/><text x="32" y="38" text-anchor="middle" font-size="22" fill="#2766c9" font-family="sans-serif">${name.slice(0, 1)}</text></svg>`
  )}`

export const FIXTURE_ACTIVITIES: Record<string, SharedActivity> = {
  'act-weekend-ai': {
    id: 'act-weekend-ai',
    threadId: 'ath-weekend-chat',
    draftId: 'draft-weekend-ai',
    title: '周末聊聊：AI 与创作',
    purpose: '围绕 AI 工具如何改变创作流程。',
    format: '线上',
    durationLabel: '1 小时',
    timezone: 'Asia/Shanghai（北京时间 UTC+8）',
    status: 'pending-confirmation',
    source: 'fixture',
    updatedAt: FIXED_TS,
    selectedCandidateId: 'cand-sun-20',
    participants: [
      {
        id: 'p-10001',
        userId: '10001',
        name: '周然',
        role: '发起人',
        avatarUrl: AVATAR('周'),
        participation: 'accepted',
        availability: 'available',
        availabilitySource: 'self',
        checkedAt: '2026-11-27 10:00',
        canReadInvite: true,
        canSendInvite: true
      },
      {
        id: 'p-10002',
        userId: '10002',
        name: '林予',
        role: '参与者',
        avatarUrl: AVATAR('林'),
        participation: 'pending',
        availability: 'available',
        availabilitySource: 'authorized-agent',
        checkedAt: '2026-11-27 09:58',
        canReadInvite: true,
        canSendInvite: false
      },
      {
        id: 'p-10003',
        userId: '10003',
        name: '陈默',
        role: '参与者',
        avatarUrl: AVATAR('陈'),
        participation: 'accepted',
        availability: 'available',
        availabilitySource: 'manual',
        checkedAt: '2026-11-27 09:40',
        canReadInvite: true,
        canSendInvite: false
      },
      {
        id: 'p-10004',
        userId: '10004',
        name: '苏禾',
        role: '参与者',
        avatarUrl: AVATAR('苏'),
        participation: 'pending',
        availability: 'available',
        availabilitySource: 'authorized-agent',
        checkedAt: '2026-11-27 09:55',
        canReadInvite: true,
        canSendInvite: false
      },
      {
        id: 'p-10005',
        userId: '10005',
        name: '许澄',
        role: '参与者',
        avatarUrl: AVATAR('许'),
        participation: 'pending',
        availability: 'available',
        availabilitySource: 'authorized-agent',
        checkedAt: '2026-11-27 09:56',
        canReadInvite: true,
        canSendInvite: false
      }
    ],
    candidates: [
      {
        id: 'cand-sun-20',
        startAt: '2026-11-29T20:00:00+08:00',
        endAt: '2026-11-29T21:00:00+08:00',
        timezone: 'Asia/Shanghai',
        label: '11月29日 周日 20:00-21:00',
        availableCount: 5,
        participantTotal: 5,
        selected: true,
        confirmedByServer: false,
        updatedAt: '2026-11-27 10:00',
        source: 'fixture',
        feedback: [
          { participantId: 'p-10001', availability: 'available', source: 'self' },
          { participantId: 'p-10002', availability: 'available', source: 'authorized-agent' },
          { participantId: 'p-10003', availability: 'available', source: 'manual' },
          { participantId: 'p-10004', availability: 'available', source: 'authorized-agent' },
          { participantId: 'p-10005', availability: 'available', source: 'authorized-agent' }
        ]
      },
      {
        id: 'cand-sat-15',
        startAt: '2026-11-28T15:00:00+08:00',
        endAt: '2026-11-28T16:00:00+08:00',
        timezone: 'Asia/Shanghai',
        label: '11月28日 周六 15:00-16:00',
        availableCount: 4,
        participantTotal: 5,
        selected: false,
        confirmedByServer: false,
        updatedAt: '2026-11-27 10:00',
        source: 'fixture',
        feedback: [
          { participantId: 'p-10001', availability: 'available', source: 'self' },
          { participantId: 'p-10002', availability: 'available', source: 'authorized-agent' },
          { participantId: 'p-10003', availability: 'unavailable', source: 'manual' },
          { participantId: 'p-10004', availability: 'available', source: 'authorized-agent' },
          { participantId: 'p-10005', availability: 'available', source: 'authorized-agent' }
        ]
      },
      {
        id: 'cand-sat-20',
        startAt: '2026-11-28T20:00:00+08:00',
        endAt: '2026-11-28T21:00:00+08:00',
        timezone: 'Asia/Shanghai',
        label: '11月28日 周六 20:00-21:00',
        availableCount: 3,
        participantTotal: 5,
        selected: false,
        confirmedByServer: false,
        updatedAt: '2026-11-27 10:00',
        source: 'fixture',
        feedback: [
          { participantId: 'p-10001', availability: 'available', source: 'self' },
          { participantId: 'p-10002', availability: 'unavailable', source: 'authorized-agent' },
          { participantId: 'p-10003', availability: 'available', source: 'manual' },
          { participantId: 'p-10004', availability: 'unknown', source: 'unknown' },
          { participantId: 'p-10005', availability: 'available', source: 'authorized-agent' }
        ]
      }
    ]
  },
  'act-empty-candidates': {
    id: 'act-empty-candidates',
    threadId: 'ath-week-plan',
    draftId: null,
    title: '本周安排整理',
    purpose: '列出可协调空档',
    format: '线上',
    durationLabel: '30 分钟',
    timezone: 'Asia/Shanghai（北京时间 UTC+8）',
    status: 'preparing',
    source: 'fixture',
    updatedAt: FIXED_TS,
    selectedCandidateId: null,
    participants: [
      {
        id: 'p-10001',
        userId: '10001',
        name: '周然',
        role: '发起人',
        avatarUrl: AVATAR('周'),
        participation: 'accepted',
        availability: 'unknown',
        availabilitySource: 'unknown',
        checkedAt: null,
        canReadInvite: true,
        canSendInvite: true
      }
    ],
    candidates: []
  }
}

export function cloneActivity(activity: SharedActivity): SharedActivity {
  return JSON.parse(JSON.stringify(activity)) as SharedActivity
}

export function buildInvitationPreview(activity: SharedActivity, candidateId: string): InvitationPreview | null {
  const candidate = activity.candidates.find((c) => c.id === candidateId)
  if (!candidate) return null
  return {
    id: `inv-preview-${activity.id}-${candidate.id}`,
    activityId: activity.id,
    candidateId: candidate.id,
    recipients: activity.participants
      .filter((p) => p.userId !== '10001')
      .map((p) => ({ id: p.userId, name: p.name })),
    title: activity.title,
    timeLabel: candidate.label,
    timezone: activity.timezone,
    body: `你好，想邀请你参加「${activity.title}」。时间：${candidate.label}（${activity.timezone}）。形式：${activity.format}，时长约 ${activity.durationLabel}。确认前不会替你报名。`,
    fieldScope: ['标题', '时间', '时区', '形式', '时长', '发起人'],
    status: 'preview',
    source: 'fixture',
    label: ACTIVITY_FIXTURE_LABEL
  }
}

export function fixtureDeliverInvitation(preview: InvitationPreview): InvitationDeliveryResult {
  return {
    invitationId: `inv-fixture-${preview.activityId}-${preview.candidateId}`,
    status: 'sent',
    deliveredCount: preview.recipients.length,
    failedCount: 0,
    message: 'Fixture 投递完成（未实际发送）',
    source: 'fixture',
    actuallySent: false
  }
}

export function resetActivityFixtures(): void {
  // Activity service holds mutable clones; reset via service.resetFixtureState.
}
