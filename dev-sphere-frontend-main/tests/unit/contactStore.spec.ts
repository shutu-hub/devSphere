import { beforeEach, describe, expect, it } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { createFixtureAdapter } from '../../src/platform/fixture'
import { resetPlatformForTests, setPlatformForTests } from '../../src/platform'
import { useContactStore } from '../../src/stores/contactStore'
import { useContactPreferenceStore } from '../../src/stores/contactPreferenceStore'
import { useGroupStore } from '../../src/stores/groupStore'

describe('contactStore', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
    resetPlatformForTests()
    setPlatformForTests(createFixtureAdapter())
    localStorage.clear()
  })

  it('loads fixture contacts and defaults selection to 林予', async () => {
    const store = useContactStore()
    await store.loadContacts()
    expect(store.contacts.length).toBeGreaterThanOrEqual(20)
    expect(store.selectedUid).toBe('10002')
    expect(store.selectedContact?.name).toBe('林予')
    expect(store.selectedContact?.bio).toBeTruthy()
    expect(store.selectedContact?.tags?.length).toBeGreaterThan(0)
  })

  it('combines search, category and repairs stale selection', async () => {
    const store = useContactStore()
    const prefs = useContactPreferenceStore()
    await store.loadContacts()
    prefs.hydrateForAccount('10001')

    store.selectContact('10002')
    store.setCategory('starred')
    expect(store.visibleRows.every((c) => prefs.isStarred(c.uid))).toBe(true)

    store.searchQuery = '不存在的人xyz'
    expect(store.visibleRows).toHaveLength(0)
    expect(store.selectedUid).toBeNull()

    store.clearFilters()
    expect(store.category).toBe('friends')
    expect(store.visibleRows.length).toBeGreaterThan(0)
  })

  it('sorts by name with letter sections and recent by time', async () => {
    const store = useContactStore()
    await store.loadContacts()
    store.setSortMode('name')
    expect(store.effectiveSort).toBe('name')
    expect(store.listSections.some((s) => s.label.length === 1)).toBe(true)

    store.setSortMode('recent')
    const times = store.visibleRows.map((c) => c.lastContactAt ?? '')
    const sorted = [...times].sort((a, b) => Date.parse(b) - Date.parse(a))
    expect(times).toEqual(sorted)
  })

  it('blocks duplicate friend apply while sending/sent', async () => {
    const store = useContactStore()
    await store.searchAddable('新人')
    expect(store.searchResult?.uid).toBeTruthy()
    const first = store.applyFriend(store.searchResult!.uid)
    const second = store.applyFriend(store.searchResult!.uid)
    const [a, b] = await Promise.all([first, second])
    expect(a || b).toBe(true)
    expect([a, b].filter(Boolean)).toHaveLength(1)
    expect(store.applyStatus).toBe('sent')
    expect(await store.applyFriend(store.searchResult!.uid)).toBe(false)
  })

  it('createGroup requires members and returns room id', async () => {
    const contacts = useContactStore()
    const groups = useGroupStore()
    await contacts.loadContacts()
    const roomId = await groups.createGroup('测试群', ['10002', '10003'])
    expect(roomId).toBe('20999')
  })
})
