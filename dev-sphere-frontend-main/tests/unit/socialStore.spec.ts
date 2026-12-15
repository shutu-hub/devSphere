import { beforeEach, describe, expect, it } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { createFixtureAdapter } from '../../src/platform/fixture'
import { resetPlatformForTests, setPlatformForTests } from '../../src/platform'
import { useSocialStore } from '../../src/stores/socialStore'

describe('socialStore', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
    resetPlatformForTests()
    setPlatformForTests(createFixtureAdapter())
  })

  it('filters, clears, and keeps map/list on the same people', async () => {
    const store = useSocialStore()
    await store.loadDiscover()
    const all = store.visiblePeople.length
    expect(all).toBeGreaterThan(2)
    store.selectPerson('10002')
    expect(store.selectedPerson?.userId).toBe('10002')
    store.setFilters({ query: '林予' })
    expect(store.visiblePeople.some((p) => p.userId === '10002')).toBe(true)
    store.setFilters({ intent: 'dating', query: '' })
    expect(store.visiblePeople.every((p) => p.node.isSelf || p.intent === 'dating')).toBe(true)
    store.resetFilters()
    expect(store.visiblePeople.length).toBe(all)
  })

  it('ignores stale profile loads', async () => {
    const store = useSocialStore()
    const first = store.loadProfile('10002')
    const second = store.loadProfile('10003')
    await Promise.all([first, second])
    expect(store.profile?.userId).toBe('10003')
  })
})
