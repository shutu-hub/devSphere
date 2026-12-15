import { beforeEach, describe, expect, it } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { createFixtureAdapter } from '../../src/platform/fixture'
import { resetPlatformForTests, setPlatformForTests } from '../../src/platform'
import { useExperienceStore } from '../../src/stores/experienceStore'
import { resetSocialFixtures } from '../../tests/fixtures/social-data'
import * as socialService from '../../src/services/socialService'

describe('experienceStore', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
    resetPlatformForTests()
    setPlatformForTests(createFixtureAdapter())
    resetSocialFixtures()
  })

  it('does not advance when only one side has joined', async () => {
    const store = useExperienceStore()
    await store.load('exp-one-sided')
    expect(store.record?.bothJoined).toBe(false)
    const stage = store.record?.stage
    await store.advance('story')
    expect(store.record?.stage).toBe(stage)
    expect(store.error).toMatch(/双方/)
  })

  it('keeps previous stage when service refuses a jump', async () => {
    const store = useExperienceStore()
    await store.load('exp-weekend-photo')
    expect(store.record?.stage).toBe('story')
    await store.advance('photo')
    expect(store.record?.stage).toBe('story')
    expect(store.error).toMatch(/拒绝/)
  })

  it('isolates an older load after leave', async () => {
    const store = useExperienceStore()
    const pending = store.load('exp-weekend-photo')
    store.leave()
    await pending
    expect(store.record).toBeNull()
  })

  it('does not call IM send for local experience chat', async () => {
    const store = useExperienceStore()
    await store.load('exp-weekend-photo')
    const before = store.messages.length
    store.sendLocal('本地体验消息')
    expect(store.messages.length).toBe(before + 1)
    expect(store.messages.at(-1)?.roomId.startsWith('experience:')).toBe(true)
  })

  it('blocks continuePrivateChat until chat stage', async () => {
    const store = useExperienceStore()
    await store.load('exp-weekend-photo')
    expect(store.record?.stage).toBe('story')
    expect(await store.continuePrivateChat()).toBeNull()
    expect(store.error).toMatch(/尚未结束|聊彼此/)
    await store.advance('chat')
    expect(store.record?.stage).toBe('chat')
    expect(await store.continuePrivateChat()).toBe('20003')
  })
})

describe('experience service join threshold', () => {
  beforeEach(() => {
    resetPlatformForTests()
    setPlatformForTests(createFixtureAdapter())
    resetSocialFixtures()
  })

  it('refuses advance until both joined', async () => {
    const result = await socialService.advanceExperience('exp-one-sided', 'story')
    expect(result.status).toBe('unavailable')
  })
})
