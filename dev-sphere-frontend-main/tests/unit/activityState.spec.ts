import { beforeEach, describe, expect, it } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { createFixtureAdapter } from '../../src/platform/fixture'
import { resetPlatformForTests, setPlatformForTests } from '../../src/platform'
import {
  applyServerStatus,
  clearCandidateSelection,
  selectCandidateLocally
} from '../../src/features/activity/activityState'
import {
  availabilityLabel,
  canTransition,
  participationLabel,
  whitelistActivityFields
} from '../../src/features/activity/mappers'
import { FIXTURE_ACTIVITIES } from '../../src/features/activity/fixtureData'
import {
  getSendInvitationCallCount,
  resetAgentServiceState
} from '../../src/services/agentService'
import { resetActivityServiceState } from '../../src/services/activityService'
import * as activityService from '../../src/services/activityService'
import { useActivityStore } from '../../src/stores/activityStore'
import { FIXTURE_DRAFTS } from '../../src/features/agent/fixtureData'

describe('activity state machine and busy/join separation', () => {
  it('only advances with server confirmation', () => {
    const activity = structuredClone(FIXTURE_ACTIVITIES['act-weekend-ai'])
    const local = applyServerStatus(activity, 'confirmed', false)
    expect(local.ok).toBe(false)

    const preparing = { ...activity, status: 'preparing' as const }
    const ok = applyServerStatus(preparing, 'pending-confirmation', true)
    expect(ok.ok).toBe(true)
    if (ok.ok) expect(ok.activity.status).toBe('pending-confirmation')
  })

  it('allows draft→preparing→pending-confirmation→confirmed', () => {
    expect(canTransition('draft', 'preparing')).toBe(true)
    expect(canTransition('preparing', 'pending-confirmation')).toBe(true)
    expect(canTransition('pending-confirmation', 'confirmed')).toBe(true)
    expect(canTransition('draft', 'confirmed')).toBe(false)
  })

  it('keeps availability text separate from participation', () => {
    expect(availabilityLabel('available')).toContain('忙闲')
    expect(participationLabel('pending')).toContain('参加')
    expect(availabilityLabel('available')).not.toContain('已接受')
  })

  it('selects candidate locally without server confirmation', () => {
    const activity = structuredClone(FIXTURE_ACTIVITIES['act-weekend-ai'])
    const next = selectCandidateLocally(activity, 'cand-sat-15')
    expect(next.selectedCandidateId).toBe('cand-sat-15')
    expect(next.candidates.find((c) => c.id === 'cand-sat-15')?.confirmedByServer).toBe(false)
    const cleared = clearCandidateSelection(next)
    expect(cleared.selectedCandidateId).toBeNull()
  })

  it('whitelists activity fields', () => {
    const partial = whitelistActivityFields({
      id: 'act-1',
      title: 't',
      secretToken: 'x',
      status: 'draft'
    })
    expect(partial.id).toBe('act-1')
    expect(partial.title).toBe('t')
    expect((partial as { secretToken?: string }).secretToken).toBeUndefined()
  })
})

describe('activityStore invitation preview boundary', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
    resetPlatformForTests()
    setPlatformForTests(createFixtureAdapter())
    resetAgentServiceState()
    resetActivityServiceState()
  })

  it('preview does not call send; confirm send is separate', async () => {
    const store = useActivityStore()
    await store.load('act-weekend-ai')
    expect(store.activity?.participants.some((p) => p.availability === 'available' && p.participation === 'pending')).toBe(
      true
    )

    const before = getSendInvitationCallCount()
    const opened = await store.openPreview()
    expect(opened).toBe(true)
    expect(getSendInvitationCallCount()).toBe(before)
    expect(store.preview?.status).toBe('preview')
    expect(store.preview?.label).toBe('演示数据')

    const sent = await store.confirmSend()
    expect(sent).toBe(true)
    expect(getSendInvitationCallCount()).toBe(before + 1)
    expect(store.delivery?.actuallySent).toBe(false)
    expect(store.delivery?.message).toMatch(/未实际发送/)
  })

  it('createFromDraft returns fixture activity not real success claim', async () => {
    const store = useActivityStore()
    const id = await store.createFromDraft(structuredClone(FIXTURE_DRAFTS[0]))
    expect(id?.startsWith('act-fixture-')).toBe(true)
    expect(store.createStatus).toBe('created')
    expect(store.label).toBe('演示数据')
  })

  it('isolates older load after leave', async () => {
    const store = useActivityStore()
    const pending = store.load('act-weekend-ai')
    store.leave()
    await pending
    expect(store.activity).toBeNull()
  })

  it('marks empty candidates distinctly', async () => {
    const result = await activityService.getActivity('act-empty-candidates')
    expect(result.status).toBe('fixture')
    if (result.status === 'fixture') {
      expect(result.data.candidates).toEqual([])
    }
  })
})
