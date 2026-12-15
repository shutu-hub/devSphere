import type {
  ActivityDraft,
  AgentAuthorization,
  AgentMessage,
  AgentThread,
  StructuredSuggestion
} from './types'

const FIXED_TS = Date.UTC(2026, 10, 27, 9, 0, 0)

export const AGENT_FIXTURE_LABEL = '演示数据'

export const FIXTURE_SUGGESTION: StructuredSuggestion = {
  id: 'sug-weekend-ai',
  title: '周末聊聊：AI 与创作',
  summary: '已根据你的描述生成活动草案，可在右侧逐项修改。',
  sourceLabel: '结构化建议 · Fixture',
  fields: [
    { key: 'activityType', label: '类型', value: '交流讨论' },
    { key: 'format', label: '形式', value: '线上' },
    { key: 'durationLabel', label: '时长', value: '1 小时' },
    { key: 'timeNote', label: '时间', value: '周末 · 待协调' }
  ],
  bodySections: [
    {
      heading: '这次想聊什么',
      content: '围绕 AI 工具如何改变创作流程，交换真实使用体验与边界感。'
    },
    {
      heading: '讨论大纲',
      content: '1. 各自最近用过的工具\n2. 创作中真正省时间的地方\n3. 不想让 AI 介入的部分'
    },
    {
      heading: '会前准备',
      content: '每人带一个最近用过的例子；不必准备正式材料。'
    }
  ]
}

export const FIXTURE_THREADS: AgentThread[] = [
  {
    id: 'ath-weekend-chat',
    title: '周末一起聊聊',
    updatedAt: FIXED_TS,
    preview: '帮我组织一次关于 AI 与创作的周末交流',
    draftIds: ['draft-weekend-ai'],
    pendingConfirmationCount: 1
  },
  {
    id: 'ath-badminton',
    title: '约一次羽毛球',
    updatedAt: FIXED_TS - 3600_000,
    preview: '想约林予和陈默周末打球',
    draftIds: ['draft-badminton'],
    pendingConfirmationCount: 0
  },
  {
    id: 'ath-week-plan',
    title: '整理本周安排',
    updatedAt: FIXED_TS - 7200_000,
    preview: '帮我把本周可协调的空档列出来',
    draftIds: [],
    pendingConfirmationCount: 0
  }
]

function baseDraft(overrides: Partial<ActivityDraft> & Pick<ActivityDraft, 'id' | 'threadId'>): ActivityDraft {
  return {
    status: 'saved',
    currentVersionId: 'ver-1',
    versions: [],
    dirty: false,
    source: 'fixture',
    updatedAt: FIXED_TS,
    snapshot: {
      title: '周末聊聊：AI 与创作',
      purpose: '围绕 AI 工具如何改变创作流程，交换真实使用体验与边界感。',
      agenda: '1. 各自最近用过的工具\n2. 创作中真正省时间的地方\n3. 不想让 AI 介入的部分',
      preparations: '每人带一个最近用过的例子；不必准备正式材料。',
      activityType: '交流讨论',
      format: '线上',
      durationLabel: '1 小时',
      timeNote: '周末 · 待协调',
      body: '围绕 AI 工具如何改变创作流程，交换真实使用体验与边界感。',
      participants: [
        { id: 'p-10001', name: '周然' },
        { id: 'p-10002', name: '林予' },
        { id: 'p-10003', name: '陈默' },
        { id: 'p-10004', name: '苏禾' },
        { id: 'p-10005', name: '许澄' }
      ],
      candidateTimes: [
        {
          id: 'cand-sun-20',
          label: '11月29日 周日 20:00-21:00',
          startAt: '2026-11-29T20:00:00+08:00',
          endAt: '2026-11-29T21:00:00+08:00',
          timezone: 'Asia/Shanghai'
        }
      ]
    },
    ...overrides
  }
}

export const FIXTURE_DRAFTS: ActivityDraft[] = [
  baseDraft({
    id: 'draft-weekend-ai',
    threadId: 'ath-weekend-chat',
    currentVersionId: 'ver-2',
    versions: [
      {
        id: 'ver-1',
        draftId: 'draft-weekend-ai',
        createdAt: FIXED_TS - 1800_000,
        createdBy: '周然',
        summary: '初版标题与参与者',
        snapshot: {
          title: '周末聊聊',
          purpose: '先约一次轻松交流',
          agenda: '1. 近况\n2. 话题候选',
          preparations: '',
          activityType: '交流讨论',
          format: '线上',
          durationLabel: '1 小时',
          timeNote: '周末',
          body: '先约一次轻松交流',
          participants: [
            { id: 'p-10001', name: '周然' },
            { id: 'p-10002', name: '林予' }
          ],
          candidateTimes: []
        }
      },
      {
        id: 'ver-2',
        draftId: 'draft-weekend-ai',
        createdAt: FIXED_TS,
        createdBy: '周然',
        summary: '补充大纲与五位参与者',
        snapshot: baseDraft({ id: 'draft-weekend-ai', threadId: 'ath-weekend-chat' }).snapshot
      }
    ]
  }),
  baseDraft({
    id: 'draft-badminton',
    threadId: 'ath-badminton',
    snapshot: {
      title: '周末羽毛球',
      purpose: '轻松打一场，不记比分。',
      agenda: '1. 约场地\n2. 确认人数',
      preparations: '自备球拍',
      activityType: '运动',
      format: '线下',
      durationLabel: '2 小时',
      timeNote: '周六下午 · 待协调',
      body: '轻松打一场，不记比分。',
      participants: [
        { id: 'p-10001', name: '周然' },
        { id: 'p-10002', name: '林予' },
        { id: 'p-10003', name: '陈默' }
      ],
      candidateTimes: []
    }
  })
]

export const FIXTURE_MESSAGES: Record<string, AgentMessage[]> = {
  'ath-weekend-chat': [
    {
      id: 'am-1',
      threadId: 'ath-weekend-chat',
      role: 'user',
      text: '帮我组织一次周末活动，主题是 AI 与创作，想约林予、陈默、苏禾和许澄一起线上聊聊。',
      createdAt: FIXED_TS - 120_000
    },
    {
      id: 'am-2',
      threadId: 'ath-weekend-chat',
      role: 'agent',
      text: '已根据你的描述生成右侧活动草案。你可以继续改标题、参与者或大纲；保存草案不会创建共享活动。',
      createdAt: FIXED_TS - 90_000,
      suggestion: FIXTURE_SUGGESTION,
      source: 'fixture'
    }
  ],
  'ath-badminton': [
    {
      id: 'am-b1',
      threadId: 'ath-badminton',
      role: 'agent',
      text: '羽毛球草案已准备好。确认场地前先保存一版，再决定是否创建活动。',
      createdAt: FIXED_TS - 3600_000,
      source: 'fixture'
    }
  ],
  'ath-week-plan': [
    {
      id: 'am-w1',
      threadId: 'ath-week-plan',
      role: 'agent',
      text: '这是私人 Agent。告诉我你想整理哪一类安排，我会给出可编辑的结构化建议。',
      createdAt: FIXED_TS - 7200_000,
      source: 'fixture'
    }
  ]
}

export const FIXTURE_AUTHORIZATIONS: AgentAuthorization[] = [
  {
    scope: 'one-shot-read',
    granted: true,
    label: '单次读取当前会话上下文',
    source: 'fixture'
  },
  {
    scope: 'long-term-memory',
    granted: false,
    label: '长期记忆（服务未返回授权，未授权）',
    source: 'unsupported'
  },
  {
    scope: 'availability-query',
    granted: true,
    label: '查询已授权参与者忙闲（演示）',
    source: 'fixture'
  },
  {
    scope: 'send-invitation',
    granted: false,
    label: '代表发送邀请（真实投递未接入）',
    source: 'unsupported'
  }
]

const REPLY_MAP: Array<{ match: RegExp; text: string; suggestion?: StructuredSuggestion }> = [
  {
    match: /时间|协调|候选|邀请/,
    text: '已按授权范围检索忙闲，并在右侧列出候选时间。选择候选只会更新待提交选择；预览邀请不会发送。',
    suggestion: undefined
  },
  {
    match: /羽毛|打球/,
    text: '已整理羽毛球草案字段。保存后可再决定是否创建共享活动。'
  },
  {
    match: /.*/,
    text: '已记录你的上下文，并更新结构化建议。右侧草案可逐项修改；未保存离开会被提示。',
    suggestion: FIXTURE_SUGGESTION
  }
]

export function resolveAgentReply(prompt: string): { text: string; suggestion?: StructuredSuggestion } {
  const hit = REPLY_MAP.find((item) => item.match.test(prompt))
  return hit ?? { text: '已收到。' }
}

let draftSaveFailOnce = false

export function setDraftSaveFailOnce(value: boolean): void {
  draftSaveFailOnce = value
}

export function consumeDraftSaveFailOnce(): boolean {
  if (!draftSaveFailOnce) return false
  draftSaveFailOnce = false
  return true
}

export function resetAgentFixtures(): void {
  draftSaveFailOnce = false
  // Mutable draft clones live in the service layer; this flag is the only process state.
}

export function cloneDraft(draft: ActivityDraft): ActivityDraft {
  return JSON.parse(JSON.stringify(draft)) as ActivityDraft
}

export function cloneMessages(list: AgentMessage[]): AgentMessage[] {
  return JSON.parse(JSON.stringify(list)) as AgentMessage[]
}
