import { beforeEach, describe, expect, it } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { createFixtureAdapter } from '../../src/platform/fixture'
import { resetPlatformForTests, setPlatformForTests } from '../../src/platform'
import {
  applySaveFailure,
  applySaveSuccess,
  beginSaving,
  markDraftDirty,
  restoreVersion,
  shouldWarnUnsaved
} from '../../src/features/agent/agentState'
import { asStringId, sanitizeAgentMessage } from '../../src/features/agent/mappers'
import { FIXTURE_DRAFTS, setDraftSaveFailOnce } from '../../src/features/agent/fixtureData'
import { resetAgentServiceState } from '../../src/services/agentService'
import * as agentService from '../../src/services/agentService'
import { useAgentStore } from '../../src/stores/agentStore'

describe('agent mappers and draft state', () => {
  it('keeps string IDs and rejects unsafe numbers', () => {
    expect(asStringId('ath-1')).toBe('ath-1')
    expect(asStringId(10001)).toBe('10001')
    expect(asStringId(Number.MAX_SAFE_INTEGER + 2)).toBeNull()
  })

  it('sanitizes agent messages with whitelist fields', () => {
    const ok = sanitizeAgentMessage({
      id: 'am-1',
      threadId: 'ath-1',
      role: 'agent',
      text: 'hello',
      createdAt: 1,
      secret: 'nope'
    })
    expect(ok?.id).toBe('am-1')
    expect((ok as { secret?: string } | null)?.secret).toBeUndefined()
  })

  it('tracks dirty save failure and restore confirmation', () => {
    const base = structuredClone(FIXTURE_DRAFTS[0])
    const dirty = markDraftDirty(base, { title: '新标题' })
    expect(shouldWarnUnsaved(dirty)).toBe(true)
    const saving = beginSaving(dirty)
    const failed = applySaveFailure(saving, 'boom')
    expect(failed.ok).toBe(false)
    expect(failed.draft.status).toBe('failed')
    expect(failed.draft.dirty).toBe(true)

    const saved = applySaveSuccess(dirty, 'ver-x', 'test', '周然')
    expect(saved.ok).toBe(true)
    if (!saved.ok) return
    const blocked = restoreVersion(saved.draft, 'ver-1', false)
    expect(blocked.restored).toBe(false)
    const restored = restoreVersion(saved.draft, 'ver-1', true)
    expect(restored.restored).toBe(true)
    expect(restored.draft.snapshot.title).toBe('周末聊聊')
  })
})

describe('agentStore', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
    resetPlatformForTests()
    setPlatformForTests(createFixtureAdapter())
    resetAgentServiceState()
  })

  it('bootstraps threads and isolates stale reply after leave', async () => {
    const store = useAgentStore()
    await store.bootstrap('ath-weekend-chat')
    expect(store.threads.length).toBeGreaterThan(0)
    expect(store.activeThreadId).toBe('ath-weekend-chat')
    expect(store.label).toBe('演示数据')

    const pending = store.ask('帮我协调时间')
    store.leave()
    await pending
    expect(store.messages).toEqual([])
  })

  it('saves draft and keeps edits on failure retry path', async () => {
    const store = useAgentStore()
    await store.bootstrap('ath-weekend-chat')
    store.patchDraft({ title: '修改后的标题' })
    expect(store.hasUnsaved).toBe(true)

    setDraftSaveFailOnce(true)
    const failed = await store.saveActiveDraft()
    expect(failed).toBe(false)
    expect(store.activeDraft?.snapshot.title).toBe('修改后的标题')
    expect(store.saveError).toMatch(/失败|重试/)

    const ok = await store.saveActiveDraft()
    expect(ok).toBe(true)
    expect(store.activeDraft?.status).toBe('saved')
    expect(store.hasUnsaved).toBe(false)
  })

  it('separates save from create and does not claim service create', async () => {
    const store = useAgentStore()
    await store.bootstrap('ath-weekend-chat')
    const beforeVersions = store.activeDraft?.versions.length ?? 0
    await store.saveActiveDraft('单元测试保存')
    expect((store.activeDraft?.versions.length ?? 0)).toBeGreaterThan(beforeVersions)
  })

  it('lists fixture threads when platform is fixture', async () => {
    const result = await agentService.listThreads()
    expect(result.status).toBe('fixture')
    if (result.status === 'fixture') {
      expect(result.data.length).toBeGreaterThan(0)
      expect(result.label).toBe('演示数据')
    }
  })

  it('assigns unique ids for each new thread and keeps them in listThreads', async () => {
    const first = await agentService.createThread('一')
    const second = await agentService.createThread('二')
    expect(first.status).toBe('fixture')
    expect(second.status).toBe('fixture')
    if (first.status !== 'fixture' || second.status !== 'fixture') return
    expect(first.data.id).not.toBe(second.data.id)
    const listed = await agentService.listThreads()
    expect(listed.status).toBe('fixture')
    if (listed.status === 'fixture') {
      expect(listed.data.some((t) => t.id === first.data.id)).toBe(true)
      expect(listed.data.some((t) => t.id === second.data.id)).toBe(true)
    }
  })
})
