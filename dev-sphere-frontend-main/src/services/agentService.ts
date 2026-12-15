import { getPlatform } from '../platform'
import {
  AGENT_FIXTURE_LABEL,
  FIXTURE_AUTHORIZATIONS,
  FIXTURE_DRAFTS,
  FIXTURE_MESSAGES,
  FIXTURE_THREADS,
  cloneDraft,
  cloneMessages,
  consumeDraftSaveFailOnce,
  resolveAgentReply,
  resetAgentFixtures
} from '../features/agent/fixtureData'
import {
  applySaveFailure,
  applySaveSuccess,
  beginSaving,
  restoreVersion
} from '../features/agent/agentState'
import type {
  ActivityDraft,
  AgentAuthorization,
  AgentMessage,
  AgentReplyResult,
  AgentThread,
  CapabilityResult,
  DraftSnapshot,
  StructuredSuggestion
} from '../features/agent/types'
import { applySuggestionToDraft } from '../features/agent/mappers'

function fixtureCap<T>(data: T): CapabilityResult<T> {
  return { status: 'fixture', source: 'fixture', data, label: AGENT_FIXTURE_LABEL }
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

let draftState: ActivityDraft[] = FIXTURE_DRAFTS.map(cloneDraft)
let threadState: AgentThread[] = FIXTURE_THREADS.map((t) => ({ ...t, draftIds: [...t.draftIds] }))
let messageState: Record<string, AgentMessage[]> = Object.fromEntries(
  Object.entries(FIXTURE_MESSAGES).map(([k, v]) => [k, cloneMessages(v)])
)
let sendInvitationCalls = 0
let threadSeq = 0
let draftSeq = 0

export function resetAgentServiceState(): void {
  resetAgentFixtures()
  draftState = FIXTURE_DRAFTS.map(cloneDraft)
  threadState = FIXTURE_THREADS.map((t) => ({ ...t, draftIds: [...t.draftIds] }))
  messageState = Object.fromEntries(
    Object.entries(FIXTURE_MESSAGES).map(([k, v]) => [k, cloneMessages(v)])
  )
  sendInvitationCalls = 0
  threadSeq = 0
  draftSeq = 0
}

export function getSendInvitationCallCount(): number {
  return sendInvitationCalls
}

/** Test hook: invitation send must not be called from preview. */
export function noteInvitationSendAttempt(): void {
  sendInvitationCalls += 1
}

export async function listThreads(): Promise<CapabilityResult<AgentThread[]>> {
  if (!isFixture()) return unsupported('私人 Agent 会话服务尚未接入。')
  return fixtureCap(threadState.map((t) => ({ ...t, draftIds: [...t.draftIds] })))
}

export async function listDrafts(): Promise<CapabilityResult<ActivityDraft[]>> {
  if (!isFixture()) return unsupported('草案服务尚未接入。')
  return fixtureCap(draftState.map(cloneDraft))
}

export async function getDraft(draftId: string): Promise<CapabilityResult<ActivityDraft>> {
  if (!isFixture()) return unsupported('草案服务尚未接入。')
  const found = draftState.find((d) => d.id === draftId)
  if (!found) return unavailable('未找到草案')
  return fixtureCap(cloneDraft(found))
}

export async function listMessages(threadId: string): Promise<CapabilityResult<AgentMessage[]>> {
  if (!isFixture()) return unsupported('私人 Agent 消息服务尚未接入。')
  return fixtureCap(cloneMessages(messageState[threadId] ?? []))
}

export async function listAuthorizations(): Promise<CapabilityResult<AgentAuthorization[]>> {
  if (!isFixture()) return unsupported('授权服务尚未接入，不能显示为已授权。')
  return fixtureCap(FIXTURE_AUTHORIZATIONS.map((a) => ({ ...a })))
}

export async function sendAgentMessage(
  threadId: string,
  text: string,
  signal?: AbortSignal
): Promise<CapabilityResult<AgentReplyResult>> {
  if (signal?.aborted) return unavailable('已停止')
  if (!isFixture()) {
    return unsupported('私人 Agent 回复服务尚未接入，不会发送真实请求。')
  }
  await new Promise<void>((resolve, reject) => {
    const timer = setTimeout(resolve, 160)
    signal?.addEventListener('abort', () => {
      clearTimeout(timer)
      reject(new DOMException('aborted', 'AbortError'))
    })
  }).catch((err: unknown) => {
    if (err instanceof DOMException && err.name === 'AbortError') return
    throw err
  })
  if (signal?.aborted) return unavailable('已停止')

  const userMsg: AgentMessage = {
    id: `am-user-${threadId}-${(messageState[threadId]?.length ?? 0) + 1}`,
    threadId,
    role: 'user',
    text,
    createdAt: Date.UTC(2026, 10, 27, 9, 20, 0)
  }
  const resolved = resolveAgentReply(text)
  const agentMsg: AgentMessage = {
    id: `am-agent-${threadId}-${(messageState[threadId]?.length ?? 0) + 2}`,
    threadId,
    role: 'agent',
    text: resolved.text,
    createdAt: Date.UTC(2026, 10, 27, 9, 20, 5),
    suggestion: resolved.suggestion,
    source: 'fixture'
  }
  const prev = messageState[threadId] ?? []
  messageState[threadId] = [...prev, userMsg, agentMsg]
  return fixtureCap({ messages: [userMsg, agentMsg], suggestion: resolved.suggestion })
}

export async function saveDraft(
  draftId: string,
  snapshot: DraftSnapshot,
  summary = '手动保存'
): Promise<CapabilityResult<ActivityDraft>> {
  if (!isFixture()) return unsupported('草案保存服务尚未接入。')
  const current = draftState.find((d) => d.id === draftId)
  if (!current) return unavailable('未找到草案')
  const draft = beginSaving({ ...current, snapshot })
  if (consumeDraftSaveFailOnce()) {
    const failed = applySaveFailure(draft, 'Fixture 模拟保存失败，请重试')
    if (!failed.ok) {
      const idx = draftState.findIndex((d) => d.id === draftId)
      if (idx >= 0) draftState[idx] = failed.draft
      return unavailable(failed.error)
    }
  }
  const versionId = `ver-${draft.versions.length + 1}`
  const saved = applySaveSuccess(draft, versionId, summary, '周然')
  if (!saved.ok) return unavailable(saved.error)
  const idx = draftState.findIndex((d) => d.id === draftId)
  if (idx >= 0) draftState[idx] = saved.draft
  return fixtureCap(cloneDraft(saved.draft))
}

export async function restoreDraftVersion(
  draftId: string,
  versionId: string,
  confirmed: boolean
): Promise<CapabilityResult<ActivityDraft>> {
  if (!isFixture()) return unsupported('草案版本服务尚未接入。')
  const current = draftState.find((d) => d.id === draftId)
  if (!current) return unavailable('未找到草案')
  const result = restoreVersion(current, versionId, confirmed)
  if (!result.restored) return unavailable(result.reason ?? '无法恢复')
  const idx = draftState.findIndex((d) => d.id === draftId)
  if (idx >= 0) draftState[idx] = result.draft
  return fixtureCap(cloneDraft(result.draft))
}

export async function applySuggestion(
  draftId: string,
  suggestion: StructuredSuggestion
): Promise<CapabilityResult<ActivityDraft>> {
  if (!isFixture()) return unsupported('草案服务尚未接入。')
  const current = draftState.find((d) => d.id === draftId)
  if (!current) return unavailable('未找到草案')
  const next = applySuggestionToDraft(current, suggestion)
  const idx = draftState.findIndex((d) => d.id === draftId)
  if (idx >= 0) draftState[idx] = next
  return fixtureCap(cloneDraft(next))
}

export async function createThread(title: string): Promise<CapabilityResult<AgentThread>> {
  if (!isFixture()) return unsupported('私人 Agent 会话服务尚未接入。')
  threadSeq += 1
  const id = `ath-local-${Date.now()}-${threadSeq}`
  const thread: AgentThread = {
    id,
    title: title || '新对话',
    updatedAt: Date.UTC(2026, 10, 27, 9, 10, 0),
    preview: '新的私人 Agent 对话',
    draftIds: [],
    pendingConfirmationCount: 0
  }
  threadState = [thread, ...threadState]
  messageState[id] = [
    {
      id: `am-welcome-${id}`,
      threadId: id,
      role: 'agent',
      text: '这是私人 Agent。描述你想组织的活动，我会给出可编辑的结构化建议。',
      createdAt: Date.UTC(2026, 10, 27, 9, 10, 0),
      source: 'fixture'
    }
  ]
  return fixtureCap(thread)
}

/** Create an empty draft for a thread that has none (new sessions). */
export async function createEmptyDraft(threadId: string): Promise<CapabilityResult<ActivityDraft>> {
  if (!isFixture()) return unsupported('草案服务尚未接入。')
  const existing = draftState.find((d) => d.threadId === threadId)
  if (existing) return fixtureCap(cloneDraft(existing))
  draftSeq += 1
  const id = `draft-local-${Date.now()}-${draftSeq}`
  const draft: ActivityDraft = {
    id,
    threadId,
    status: 'draft',
    currentVersionId: null,
    versions: [],
    dirty: false,
    source: 'fixture',
    updatedAt: Date.UTC(2026, 10, 27, 9, 15, 0),
    snapshot: {
      title: '未命名活动',
      purpose: '',
      agenda: '',
      preparations: '',
      activityType: '交流讨论',
      format: '线上',
      durationLabel: '1 小时',
      timeNote: '待协调',
      body: '',
      participants: [{ id: 'p-10001', name: '周然' }],
      candidateTimes: []
    }
  }
  draftState = [...draftState, draft]
  const threadIdx = threadState.findIndex((t) => t.id === threadId)
  if (threadIdx >= 0) {
    const thread = threadState[threadIdx]!
    threadState[threadIdx] = {
      ...thread,
      draftIds: thread.draftIds.includes(id) ? thread.draftIds : [...thread.draftIds, id]
    }
  }
  return fixtureCap(cloneDraft(draft))
}
