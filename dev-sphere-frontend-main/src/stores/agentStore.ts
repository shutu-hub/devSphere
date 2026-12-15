import { computed, ref } from 'vue'
import { defineStore } from 'pinia'
import type {
  ActivityDraft,
  AgentAuthorization,
  AgentMessage,
  AgentReplyStatus,
  AgentThread,
  DraftSnapshot,
  StructuredSuggestion
} from '../features/agent/types'
import { markDraftDirty, shouldWarnUnsaved } from '../features/agent/agentState'
import * as agentService from '../services/agentService'
import { useSessionStore } from './sessionStore'

export const useAgentStore = defineStore('desktop-agent', () => {
  const threads = ref<AgentThread[]>([])
  const drafts = ref<ActivityDraft[]>([])
  const activeThreadId = ref<string | null>(null)
  const activeDraftId = ref<string | null>(null)
  const messages = ref<AgentMessage[]>([])
  const authorizations = ref<AgentAuthorization[]>([])
  const label = ref<string | null>(null)
  const bootStatus = ref<'idle' | 'loading' | 'ready' | 'error'>('idle')
  const bootError = ref<string | null>(null)
  const replyStatus = ref<AgentReplyStatus>('idle')
  const replyError = ref<string | null>(null)
  const saveError = ref<string | null>(null)
  const createActivityError = ref<string | null>(null)
  const settingsOpen = ref(false)

  let bootGen = 0
  let threadGen = 0
  let replyAbort: AbortController | null = null
  let replyGen = 0

  const activeThread = computed(
    () => threads.value.find((t) => t.id === activeThreadId.value) ?? null
  )
  const activeDraft = computed(
    () => drafts.value.find((d) => d.id === activeDraftId.value) ?? null
  )
  const draftCount = computed(() => drafts.value.length)
  const pendingCount = computed(() =>
    threads.value.reduce((sum, t) => sum + t.pendingConfirmationCount, 0)
  )
  const hasUnsaved = computed(() => shouldWarnUnsaved(activeDraft.value))

  function upsertDraft(draft: ActivityDraft): void {
    const idx = drafts.value.findIndex((d) => d.id === draft.id)
    if (idx >= 0) drafts.value[idx] = draft
    else drafts.value = [...drafts.value, draft]
  }

  async function bootstrap(preferredThreadId?: string | null): Promise<void> {
    const token = ++bootGen
    bootStatus.value = 'loading'
    bootError.value = null
    const [threadResult, draftResult, authResult] = await Promise.all([
      agentService.listThreads(),
      agentService.listDrafts(),
      agentService.listAuthorizations()
    ])
    if (token !== bootGen) return

    if (threadResult.status === 'fixture' || threadResult.status === 'available') {
      threads.value = threadResult.data
      label.value = threadResult.status === 'fixture' ? threadResult.label : null
    } else {
      threads.value = []
      bootError.value = threadResult.reason
      bootStatus.value = 'error'
      label.value = null
      return
    }

    if (draftResult.status === 'fixture' || draftResult.status === 'available') {
      drafts.value = draftResult.data
      if (draftResult.status === 'fixture') label.value = draftResult.label
    } else {
      drafts.value = []
    }

    if (authResult.status === 'fixture' || authResult.status === 'available') {
      authorizations.value = authResult.data
    } else {
      authorizations.value = []
    }

    bootStatus.value = 'ready'
    const preferred =
      preferredThreadId && threads.value.some((t) => t.id === preferredThreadId)
        ? preferredThreadId
        : threads.value[0]?.id ?? null
    if (preferred) await selectThread(preferred)
  }

  async function selectThread(threadId: string): Promise<void> {
    if (hasUnsaved.value && activeDraftId.value) {
      // Caller should confirm; store still allows explicit force via discard.
    }
    stopReply()
    const token = ++threadGen
    activeThreadId.value = threadId
    const thread = threads.value.find((t) => t.id === threadId)
    activeDraftId.value = thread?.draftIds[0] ?? drafts.value.find((d) => d.threadId === threadId)?.id ?? null
    replyStatus.value = 'idle'
    replyError.value = null
    const result = await agentService.listMessages(threadId)
    if (token !== threadGen || activeThreadId.value !== threadId) return
    if (result.status === 'fixture' || result.status === 'available') {
      messages.value = result.data
      if (result.status === 'fixture') label.value = result.label
      return
    }
    messages.value = []
    replyError.value = result.reason
    replyStatus.value = 'error'
  }

  async function selectDraft(draftId: string): Promise<void> {
    const draft = drafts.value.find((d) => d.id === draftId)
    if (!draft) return
    activeDraftId.value = draftId
    if (draft.threadId !== activeThreadId.value) {
      await selectThread(draft.threadId)
      activeDraftId.value = draftId
    }
  }

  function patchDraft(patch: Partial<DraftSnapshot>): void {
    const current = activeDraft.value
    if (!current) return
    upsertDraft(markDraftDirty(current, patch))
  }

  async function ensureDraftForActiveThread(): Promise<ActivityDraft | null> {
    if (activeDraft.value) return activeDraft.value
    const threadId = activeThreadId.value
    if (!threadId) return null
    const result = await agentService.createEmptyDraft(threadId)
    if (result.status !== 'fixture' && result.status !== 'available') {
      createActivityError.value = result.reason
      return null
    }
    upsertDraft(result.data)
    activeDraftId.value = result.data.id
    const thread = threads.value.find((t) => t.id === threadId)
    if (thread && !thread.draftIds.includes(result.data.id)) {
      threads.value = threads.value.map((t) =>
        t.id === threadId ? { ...t, draftIds: [...t.draftIds, result.data.id] } : t
      )
    }
    return result.data
  }

  async function saveActiveDraft(summary = '手动保存'): Promise<boolean> {
    const current = activeDraft.value
    if (!current) return false
    const draftId = current.id
    const snapshotToSave = JSON.parse(JSON.stringify(current.snapshot)) as DraftSnapshot
    saveError.value = null
    upsertDraft({ ...current, status: 'saving' })
    const result = await agentService.saveDraft(draftId, snapshotToSave, summary)
    if (activeDraftId.value !== draftId) return false
    const latest = drafts.value.find((d) => d.id === draftId)
    if (result.status === 'fixture' || result.status === 'available') {
      // Preserve edits typed while the save request was in flight.
      if (latest?.dirty && JSON.stringify(latest.snapshot) !== JSON.stringify(snapshotToSave)) {
        upsertDraft({
          ...result.data,
          snapshot: latest.snapshot,
          dirty: true,
          status: 'draft'
        })
      } else {
        upsertDraft(result.data)
      }
      if (result.status === 'fixture') label.value = result.label
      return true
    }
    upsertDraft({
      ...(latest ?? current),
      status: 'failed',
      dirty: true
    })
    saveError.value = result.reason
    return false
  }

  async function restoreVersion(versionId: string, confirmed: boolean): Promise<boolean> {
    const current = activeDraft.value
    if (!current) return false
    const result = await agentService.restoreDraftVersion(current.id, versionId, confirmed)
    if (result.status === 'fixture' || result.status === 'available') {
      upsertDraft(result.data)
      return true
    }
    saveError.value = result.reason
    return false
  }

  /** Explicit user action only — ask() must not call this automatically. */
  async function copySuggestion(suggestion: StructuredSuggestion): Promise<boolean> {
    const ensured = await ensureDraftForActiveThread()
    if (!ensured) return false
    const result = await agentService.applySuggestion(ensured.id, suggestion)
    if (result.status === 'fixture' || result.status === 'available') {
      upsertDraft(result.data)
      return true
    }
    saveError.value = result.reason ?? '无法复制到草案'
    return false
  }

  async function ask(text: string): Promise<void> {
    const threadId = activeThreadId.value
    if (!threadId || !text.trim()) return
    stopReply()
    const token = ++replyGen
    const controller = new AbortController()
    replyAbort = controller
    replyStatus.value = 'loading'
    replyError.value = null
    const pendingId = `pending-${token}`
    messages.value = [
      ...messages.value,
      {
        id: `local-user-${token}`,
        threadId,
        role: 'user',
        text,
        createdAt: Date.now()
      },
      {
        id: pendingId,
        threadId,
        role: 'agent',
        text: '正在根据私人上下文组织回答…',
        createdAt: Date.now(),
        pending: true
      }
    ]
    try {
      const result = await agentService.sendAgentMessage(threadId, text, controller.signal)
      if (token !== replyGen || activeThreadId.value !== threadId) return
      messages.value = messages.value.filter((m) => m.id !== pendingId)
      if (result.status === 'fixture' || result.status === 'available') {
        // Replace optimistic user + pending with service messages
        messages.value = messages.value.filter((m) => m.id !== `local-user-${token}`)
        messages.value = [...messages.value, ...result.data.messages]
        replyStatus.value = 'ready'
        if (result.status === 'fixture') label.value = result.label
        // Do not auto-apply suggestions onto drafts; user must click「复制到草案」.
        return
      }
      replyStatus.value = 'error'
      replyError.value = result.reason
    } catch (err) {
      if (token !== replyGen) return
      messages.value = messages.value.filter((m) => m.id !== pendingId)
      if (err instanceof DOMException && err.name === 'AbortError') {
        replyStatus.value = 'stopped'
        return
      }
      replyStatus.value = 'error'
      replyError.value = '回复失败'
    } finally {
      if (replyAbort === controller) replyAbort = null
    }
  }

  function stopReply(): void {
    replyAbort?.abort()
    replyAbort = null
    replyGen += 1
    if (replyStatus.value === 'loading' || replyStatus.value === 'streaming') {
      replyStatus.value = 'stopped'
      messages.value = messages.value.filter((m) => !m.pending)
    }
  }

  async function createThread(): Promise<string | null> {
    const result = await agentService.createThread('新对话')
    if (result.status !== 'fixture' && result.status !== 'available') {
      bootError.value = result.reason
      return null
    }
    threads.value = [result.data, ...threads.value]
    await selectThread(result.data.id)
    return result.data.id
  }

  function openSettings(open = true): void {
    settingsOpen.value = open
  }

  function leave(): void {
    stopReply()
    bootGen += 1
    threadGen += 1
    activeThreadId.value = null
    activeDraftId.value = null
    messages.value = []
    replyStatus.value = 'idle'
    replyError.value = null
  }

  function clearForAccountSwitch(): void {
    leave()
    threads.value = []
    drafts.value = []
    authorizations.value = []
    label.value = null
    bootStatus.value = 'idle'
    bootError.value = null
    saveError.value = null
    createActivityError.value = null
    settingsOpen.value = false
    agentService.resetAgentServiceState()
    void useSessionStore()
  }

  return {
    threads,
    drafts,
    activeThreadId,
    activeDraftId,
    messages,
    authorizations,
    label,
    bootStatus,
    bootError,
    replyStatus,
    replyError,
    saveError,
    createActivityError,
    settingsOpen,
    activeThread,
    activeDraft,
    draftCount,
    pendingCount,
    hasUnsaved,
    bootstrap,
    selectThread,
    selectDraft,
    patchDraft,
    ensureDraftForActiveThread,
    saveActiveDraft,
    restoreVersion,
    copySuggestion,
    ask,
    stopReply,
    createThread,
    openSettings,
    leave,
    clearForAccountSwitch
  }
})
