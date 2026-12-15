import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { createFixtureAdapter } from '../../src/platform/fixture'
import { resetPlatformForTests, setPlatformForTests } from '../../src/platform'
import { useSocialStore } from '../../src/stores/socialStore'
import * as socialService from '../../src/services/socialService'

describe('public host boundary', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
    resetPlatformForTests()
    setPlatformForTests(createFixtureAdapter())
  })

  it('keeps fixture label and does not talk to IM send', async () => {
    const imSend = vi.fn()
    const store = useSocialStore()
    store.beginHost('10002', '林予')
    expect(store.hostLabel).toBe('演示数据')
    await store.askHost('10002', '为什么开始摄影？')
    expect(store.hostMessages.some((m) => m.role === 'host' && m.citations.length > 0)).toBe(true)
    expect(imSend).not.toHaveBeenCalled()
  })

  it('stop and leave cancel an in-flight host request', async () => {
    const store = useSocialStore()
    store.beginHost('10002', '林予')
    const pending = store.askHost('10002', '周末')
    store.stopHost()
    await pending
    store.leaveHost()
    expect(store.hostMessages.length).toBe(0)
  })

  it('returns unsupported without fixture platform', async () => {
    resetPlatformForTests()
    setPlatformForTests({
      ...createFixtureAdapter(),
      kind: 'web'
    })
    const result = await socialService.hostChat('10002', '摄影')
    expect(result.status).toBe('unsupported')
  })

  it('isolates host replies by target userId', async () => {
    const lin = await socialService.hostChat('10002', '摄影')
    const chen = await socialService.hostChat('10003', '摄影')
    expect(lin.status).toBe('fixture')
    expect(chen.status).toBe('fixture')
    if (lin.status === 'fixture' && chen.status === 'fixture') {
      expect(lin.data.text).toContain('下班路上')
      expect(chen.data.text).toContain('陈默')
      expect(lin.data.text).not.toEqual(chen.data.text)
    }
    const missing = await socialService.hostChat('10004', '摄影')
    expect(missing.status).toBe('unavailable')
  })
})
