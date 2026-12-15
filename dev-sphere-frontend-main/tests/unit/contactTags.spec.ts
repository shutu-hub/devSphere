import { beforeEach, describe, expect, it } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { createFixtureAdapter } from '../../src/platform/fixture'
import { resetPlatformForTests, setPlatformForTests } from '../../src/platform'
import { useContactStore } from '../../src/stores/contactStore'
import { useContactPreferenceStore } from '../../src/stores/contactPreferenceStore'
import { useSessionStore } from '../../src/stores/sessionStore'

const STORAGE_KEY = 'ds.contacts.prefs.v1:10001'

async function signedIn() {
  const session = useSessionStore()
  await session.restore()
  await session.login({ account: 'alice', password: 'x' })
  const prefs = useContactPreferenceStore()
  prefs.ensureHydrated()
  return prefs
}

function storedTags(): { id: string; label: string; memberIds: string[] }[] {
  const raw = localStorage.getItem(STORAGE_KEY)
  return raw ? JSON.parse(raw).tags : []
}

describe('contact tags', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
    resetPlatformForTests()
    setPlatformForTests(createFixtureAdapter())
    localStorage.clear()
  })

  it('creates a tag with deduped members and persists it', async () => {
    const prefs = await signedIn()

    const result = prefs.createTag('  同事 ', ['10002', '10002', '10003'])

    expect(result.ok).toBe(true)
    if (!result.ok) return
    expect(result.tag.label).toBe('同事')
    expect(result.tag.memberIds).toEqual(['10002', '10003'])
    expect(storedTags().some((t) => t.label === '同事')).toBe(true)
    expect(prefs.labelsOf('10002')).toContain('同事')
  })

  it('rejects blank and duplicate labels', async () => {
    const prefs = await signedIn()

    const blank = prefs.createTag('   ')
    expect(blank.ok).toBe(false)
    if (!blank.ok) expect(blank.error).toContain('不能为空')

    // Fixture seeds a "摄影" tag for this account.
    const duplicate = prefs.createTag(' 摄影 ')
    expect(duplicate.ok).toBe(false)
    if (!duplicate.ok) expect(duplicate.error).toContain('已存在')
  })

  it('renames a tag and refuses a clashing name', async () => {
    const prefs = await signedIn()
    const created = prefs.createTag('客户')
    if (!created.ok) throw new Error(created.error)

    const renamed = prefs.renameTag(created.tag.id, '重点客户')
    expect(renamed.ok).toBe(true)
    expect(prefs.tagById(created.tag.id)?.label).toBe('重点客户')

    const clash = prefs.renameTag(created.tag.id, '摄影')
    expect(clash.ok).toBe(false)
    expect(prefs.tagById(created.tag.id)?.label).toBe('重点客户')
  })

  it('adds and removes members through toggle', async () => {
    const prefs = await signedIn()
    const created = prefs.createTag('项目组', ['10002'])
    if (!created.ok) throw new Error(created.error)

    prefs.toggleTagMember(created.tag.id, '10003')
    expect(prefs.isMemberOf(created.tag.id, '10003')).toBe(true)
    expect(prefs.labelsOf('10003')).toContain('项目组')

    prefs.toggleTagMember(created.tag.id, '10002')
    expect(prefs.membersOfTag(created.tag.id)).toEqual(['10003'])
  })

  it('saveTag updates name and members in one call', async () => {
    const contacts = useContactStore()
    await contacts.loadContacts()
    const prefs = useContactPreferenceStore()

    const created = contacts.saveTag({ label: '同事', memberIds: ['10002'] })
    if (!created.ok) throw new Error(created.error)

    const updated = contacts.saveTag({
      tagId: created.tag.id,
      label: '同事A',
      memberIds: ['10003', '10004']
    })

    expect(updated.ok).toBe(true)
    expect(prefs.tagById(created.tag.id)?.label).toBe('同事A')
    expect(prefs.membersOfTag(created.tag.id)).toEqual(['10003', '10004'])
  })

  it('deletes a tag and leaves its filter for the friends category', async () => {
    const contacts = useContactStore()
    await contacts.loadContacts()
    const prefs = useContactPreferenceStore()

    const created = contacts.saveTag({ label: '临时', memberIds: ['10002'] })
    if (!created.ok) throw new Error(created.error)

    contacts.setCategory(`tag:${created.tag.id}`)
    expect(contacts.visibleRows.map((c) => c.uid)).toEqual(['10002'])

    contacts.removeTag(created.tag.id)
    expect(contacts.category).toBe('friends')
    expect(prefs.tagById(created.tag.id)).toBeUndefined()
    expect(contacts.tagsOf('10002')).not.toContain('临时')
  })

  it('matches contacts by local tag labels in search', async () => {
    const contacts = useContactStore()
    await contacts.loadContacts()
    const created = contacts.saveTag({ label: '甲方联系人', memberIds: ['10002'] })
    expect(created.ok).toBe(true)

    contacts.searchQuery = '甲方'
    expect(contacts.visibleRows.map((c) => c.uid)).toEqual(['10002'])
  })

  it('keeps an intentionally empty tag list after reload', async () => {
    const prefs = await signedIn()
    expect(prefs.tags.length).toBeGreaterThan(0)

    for (const tag of [...prefs.tags]) prefs.deleteTag(tag.id)
    expect(prefs.tags).toHaveLength(0)

    prefs.hydrateForAccount('10001')
    expect(prefs.tags).toHaveLength(0)
  })
})
