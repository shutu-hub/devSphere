import { beforeEach, describe, expect, it } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { createFixtureAdapter } from '../../src/platform/fixture'
import { resetPlatformForTests, setPlatformForTests } from '../../src/platform'
import { mapPathToShellVariant } from '../../src/router/desktop'
import { useAgentStore } from '../../src/stores/agentStore'
import { useActivityStore } from '../../src/stores/activityStore'
import {
  getSendInvitationCallCount,
  resetAgentServiceState
} from '../../src/services/agentService'
import { resetActivityServiceState } from '../../src/services/activityService'

describe('e2e/agent routes', () => {
  it('maps agent and schedule shell variants', () => {
    expect(mapPathToShellVariant('/agent')).toBe('agent-v13')
    expect(mapPathToShellVariant('/agent/ath-weekend-chat')).toBe('agent-v13')
    expect(mapPathToShellVariant('/agent/ath-weekend-chat/schedule/act-weekend-ai')).toBe(
      'schedule-v14'
    )
  })
})

describe('e2e/agent fixture flow', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
    resetPlatformForTests()
    setPlatformForTests(createFixtureAdapter())
    resetAgentServiceState()
    resetActivityServiceState()
  })

  it('draft → save → create activity → schedule → select → preview without send', async () => {
    const agent = useAgentStore()
    const activity = useActivityStore()

    await agent.bootstrap('ath-weekend-chat')
    expect(agent.activeDraft?.id).toBe('draft-weekend-ai')

    agent.patchDraft({ title: '周末聊聊：AI 与创作（已校对）' })
    const saved = await agent.saveActiveDraft('E2E 保存')
    expect(saved).toBe(true)
    expect(agent.activeDraft?.status).toBe('saved')

    const activityId = await activity.createFromDraft(agent.activeDraft!)
    expect(activityId).toBeTruthy()
    expect(activity.createStatus).toBe('created')
    expect(activity.label).toBe('演示数据')

    await activity.load(activityId!)
    await activity.selectCandidate('cand-sun-20')
    expect(activity.activity?.selectedCandidateId).toBe('cand-sun-20')
    expect(
      activity.activity?.candidates.find((c) => c.id === 'cand-sun-20')?.confirmedByServer
    ).toBe(false)

    const beforeSend = getSendInvitationCallCount()
    const previewed = await activity.openPreview()
    expect(previewed).toBe(true)
    expect(getSendInvitationCallCount()).toBe(beforeSend)
    expect(activity.preview?.recipients.length).toBeGreaterThan(0)
    expect(activity.preview?.timezone).toMatch(/Shanghai|UTC\+8|北京/)

    const delivered = await activity.confirmSend()
    expect(delivered).toBe(true)
    expect(getSendInvitationCallCount()).toBe(beforeSend + 1)
    expect(activity.delivery?.actuallySent).toBe(false)
  })

  it('creates unique thread ids and empty-draft path without auto-overwriting edits', async () => {
    const agent = useAgentStore()
    await agent.bootstrap('ath-week-plan')
    expect(agent.activeDraft).toBeNull()

    const a = await agent.createThread()
    const b = await agent.createThread()
    expect(a).toBeTruthy()
    expect(b).toBeTruthy()
    expect(a).not.toBe(b)

    await agent.selectThread(a!)
    const draft = await agent.ensureDraftForActiveThread()
    expect(draft?.threadId).toBe(a)
    agent.patchDraft({ title: '手工标题' })
    expect(agent.hasUnsaved).toBe(true)

    await agent.ask('帮我组织周末活动')
    expect(agent.activeDraft?.snapshot.title).toBe('手工标题')
  })

  it('refresh-style direct activity load does not depend on previous memory object', async () => {
    const activity = useActivityStore()
    activity.leave()
    await activity.load('act-weekend-ai')
    expect(activity.status).toBe('ready')
    expect(activity.activity?.title).toContain('AI')
  })
})
