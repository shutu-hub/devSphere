import { defineStore } from 'pinia'
import { computed, ref, watch } from 'vue'
import { toErrorMessage, type UserId } from '../../shared/contracts'
import { getPlatform } from '../platform'
import { tryIdString } from '../../shared/codec'
import {
  getFixtureProfileExtras,
  resolveFixtureAvatar
} from '../features/contacts/fixtureProfiles'
import { compareByName, nameInitial } from '../features/contacts/pinyin'
import type {
  ContactCategoryId,
  ContactItem,
  ContactListSection,
  ContactRow,
  ContactSortMode,
  GroupListItem,
  TagMutationResult
} from '../features/contacts/types'
import { useContactPreferenceStore } from './contactPreferenceStore'
import { useConversationStore } from './conversationStore'
import { useImNotificationStore } from './imNotificationStore'

function formatRecentTime(iso?: string): string {
  if (!iso) return ''
  const d = new Date(iso)
  if (Number.isNaN(d.getTime())) return ''
  const now = new Date()
  const sameDay =
    d.getFullYear() === now.getFullYear() &&
    d.getMonth() === now.getMonth() &&
    d.getDate() === now.getDate()
  if (sameDay) {
    return d.toLocaleTimeString('zh-CN', { hour: '2-digit', minute: '2-digit', hour12: false })
  }
  return `${d.getMonth() + 1}月${d.getDate()}日`
}

export const useContactStore = defineStore('desktop-contact', () => {
  const contacts = ref<ContactItem[]>([])
  const loading = ref(false)
  const error = ref<string | null>(null)
  const searchQuery = ref('')
  const category = ref<ContactCategoryId>('friends')
  const sortMode = ref<ContactSortMode>('recent')
  const selectedUid = ref<UserId | null>(null)
  const tagsExpanded = ref(true)
  const detailExpanded = ref(false)

  const searchError = ref<string | null>(null)
  const searchResult = ref<{
    roomId: string
    uid: UserId
    avatar: string
    name: string
    friendTarget: number
    type: number
  } | null>(null)
  const applyStatus = ref<'idle' | 'sending' | 'sent' | 'error'>('idle')
  const applyError = ref<string | null>(null)

  const isFixture = computed(() => getPlatform().kind === 'fixture')

  const enrichedContacts = computed<ContactRow[]>(() => {
    return contacts.value.map((item) => {
      const extras = isFixture.value ? getFixtureProfileExtras(item.uid) : undefined
      const avatar =
        item.avatar ||
        (isFixture.value ? resolveFixtureAvatar(item.uid) : '') ||
        ''
      return {
        ...item,
        avatar,
        ...(extras ?? {})
      }
    })
  })

  const hasRecentTimestamps = computed(() =>
    enrichedContacts.value.some((c) => Boolean(c.lastContactAt))
  )

  const effectiveSort = computed<ContactSortMode>(() => {
    if (sortMode.value === 'recent' && !hasRecentTimestamps.value) return 'name'
    return sortMode.value
  })

  const recentSortDisabledReason = computed(() =>
    hasRecentTimestamps.value ? null : '当前账号没有可靠的最近联系时间，已改用按姓名排序'
  )

  const groupRooms = computed<GroupListItem[]>(() => {
    const conversations = useConversationStore()
    return conversations.items
      .filter((c) => c.type === 1)
      .map((c) => ({
        roomId: c.id,
        name: c.name,
        avatar: c.avatar,
        memberCount: c.memberCount,
        lastActiveAt: c.activeTime ? new Date(c.activeTime).toISOString() : undefined
      }))
  })

  const categoryCounts = computed(() => {
    const prefs = useContactPreferenceStore()
    prefs.ensureHydrated()
    const notices = useImNotificationStore()
    return {
      new: notices.pendingFriendRequests.length,
      friends: enrichedContacts.value.length,
      starred: prefs.starredIds.filter((id) =>
        enrichedContacts.value.some((c) => c.uid === id)
      ).length,
      groups: groupRooms.value.length,
      tags: prefs.tags.map((t) => ({
        id: t.id,
        label: t.label,
        count: t.memberIds.filter((id) => enrichedContacts.value.some((c) => c.uid === id))
          .length
      }))
    }
  })

  /** uid → local tag labels, built once so list rows resolve in O(1). */
  const tagLabelsByUid = computed<Map<UserId, string[]>>(() => {
    const prefs = useContactPreferenceStore()
    prefs.ensureHydrated()
    const map = new Map<UserId, string[]>()
    for (const tag of prefs.tags) {
      for (const uid of tag.memberIds) {
        const list = map.get(uid)
        if (list) list.push(tag.label)
        else map.set(uid, [tag.label])
      }
    }
    return map
  })

  function tagsOf(uid: UserId): string[] {
    return tagLabelsByUid.value.get(uid) ?? []
  }

  function matchesQuery(row: ContactRow, q: string): boolean {
    if (!q) return true
    const localTags = tagLabelsByUid.value.get(row.uid) ?? []
    const hay =
      `${row.name} ${row.uid} ${(row.tags ?? []).join(' ')} ${localTags.join(' ')}`.toLowerCase()
    return hay.includes(q)
  }

  const visibleRows = computed<ContactRow[]>(() => {
    const prefs = useContactPreferenceStore()
    prefs.ensureHydrated()
    const q = searchQuery.value.trim().toLowerCase()
    let list: ContactRow[] = []

    if (category.value === 'new') {
      return []
    }
    if (category.value === 'groups') {
      return []
    }
    if (category.value === 'starred') {
      list = enrichedContacts.value.filter((c) => prefs.isStarred(c.uid))
    } else if (category.value.startsWith('tag:')) {
      const tagId = category.value.slice(4)
      const members = new Set(prefs.membersOfTag(tagId))
      list = enrichedContacts.value.filter((c) => members.has(c.uid))
    } else {
      list = [...enrichedContacts.value]
    }

    list = list.filter((c) => matchesQuery(c, q))

    if (effectiveSort.value === 'recent') {
      list.sort((a, b) => {
        const ta = a.lastContactAt ? Date.parse(a.lastContactAt) : 0
        const tb = b.lastContactAt ? Date.parse(b.lastContactAt) : 0
        if (tb !== ta) return tb - ta
        return compareByName(a.name, b.name)
      })
    } else {
      list.sort((a, b) => compareByName(a.name, b.name))
    }
    return list
  })

  const visibleGroups = computed<GroupListItem[]>(() => {
    if (category.value !== 'groups') return []
    const q = searchQuery.value.trim().toLowerCase()
    let list = [...groupRooms.value]
    if (q) {
      list = list.filter(
        (g) => g.name.toLowerCase().includes(q) || g.roomId.toLowerCase().includes(q)
      )
    }
    list.sort((a, b) => {
      const ta = a.lastActiveAt ? Date.parse(a.lastActiveAt) : 0
      const tb = b.lastActiveAt ? Date.parse(b.lastActiveAt) : 0
      return tb - ta
    })
    return list
  })

  const listSections = computed<ContactListSection[]>(() => {
    const rows = visibleRows.value
    if (!rows.length) return []
    if (effectiveSort.value === 'name') {
      const map = new Map<string, ContactRow[]>()
      for (const row of rows) {
        const key = nameInitial(row.name)
        const bucket = map.get(key) ?? []
        bucket.push(row)
        map.set(key, bucket)
      }
      return [...map.entries()]
        .sort(([a], [b]) => a.localeCompare(b))
        .map(([key, items]) => ({ key, label: key, items }))
    }
    return [{ key: 'all', label: '', items: rows }]
  })

  const selectedContact = computed(
    () => enrichedContacts.value.find((c) => c.uid === selectedUid.value) ?? null
  )

  const categoryTitle = computed(() => {
    if (category.value === 'new') return '新的朋友'
    if (category.value === 'friends') return '我的好友'
    if (category.value === 'starred') return '特别关心'
    if (category.value === 'groups') return '群聊'
    if (category.value.startsWith('tag:')) {
      const prefs = useContactPreferenceStore()
      const tag = prefs.tags.find((t) => t.id === category.value.slice(4))
      return tag?.label ?? '标签'
    }
    return '联系人'
  })

  /** Legacy grouped view used by older callers. */
  const filtered = computed(() => {
    const q = searchQuery.value.trim().toLowerCase()
    if (!q) return contacts.value
    return contacts.value.filter(
      (c) => c.name.toLowerCase().includes(q) || c.uid.toLowerCase().includes(q)
    )
  })

  const groups = computed(() => {
    const map = new Map<string, ContactItem[]>()
    for (const item of filtered.value) {
      const list = map.get(item.groupName) ?? []
      list.push(item)
      map.set(item.groupName, list)
    }
    return [...map.entries()].map(([name, items]) => ({ name, items }))
  })

  /* ------------------------------------------------------------ tag actions */

  /**
   * Create or update a local tag in one call: rename when `tagId` is given,
   * otherwise create — then sync the member selection.
   */
  function saveTag(input: {
    tagId?: string
    label: string
    memberIds: readonly UserId[]
  }): TagMutationResult {
    const prefs = useContactPreferenceStore()
    prefs.ensureHydrated()
    const result = input.tagId
      ? prefs.renameTag(input.tagId, input.label)
      : prefs.createTag(input.label, input.memberIds)
    if (!result.ok) return result
    prefs.setTagMembers(result.tag.id, input.memberIds)
    return { ok: true, tag: prefs.tagById(result.tag.id) ?? result.tag }
  }

  /** Delete a local tag and leave its filter if it is currently active. */
  function removeTag(tagId: string): void {
    useContactPreferenceStore().deleteTag(tagId)
    if (category.value === `tag:${tagId}`) category.value = 'friends'
  }

  function selectContact(uid: UserId | null): void {
    selectedUid.value = uid
    detailExpanded.value = Boolean(uid)
  }

  function setCategory(next: ContactCategoryId): void {
    category.value = next
  }

  function setSortMode(mode: ContactSortMode): void {
    if (mode === 'recent' && !hasRecentTimestamps.value) return
    sortMode.value = mode
  }

  function clearSearch(): void {
    searchQuery.value = ''
  }

  function clearFilters(): void {
    searchQuery.value = ''
    category.value = 'friends'
  }

  function repairSelection(): void {
    if (category.value === 'new' || category.value === 'groups') {
      selectedUid.value = null
      return
    }
    const visible = visibleRows.value
    if (!visible.length) {
      selectedUid.value = null
      return
    }
    if (!selectedUid.value || !visible.some((c) => c.uid === selectedUid.value)) {
      selectedUid.value = visible[0]?.uid ?? null
    }
    // Keep the compact detail drawer closed until the user taps a row; the
    // inline desktop panel renders independent of this flag.
  }

  watch([visibleRows, category], () => {
    repairSelection()
  }, { flush: 'sync' })

  async function loadContacts(): Promise<void> {
    loading.value = true
    error.value = null
    const prefs = useContactPreferenceStore()
    prefs.ensureHydrated()
    try {
      const notices = useImNotificationStore()
      const conversations = useConversationStore()
      const [result] = await Promise.all([
        getPlatform().api.invoke('contacts.list', {}),
        notices.fetchNotifications().catch(() => undefined),
        conversations.items.length ? Promise.resolve() : conversations.loadConversations()
      ])
      contacts.value = (Array.isArray(result) ? result : []).flatMap((group) =>
        (group.content ?? []).flatMap((friend) => {
          const uid = tryIdString(friend.uid)
          if (!uid) return []
          return [
            {
              uid,
              name: friend.name,
              avatar: friend.avatar,
              roomId: tryIdString(friend.roomId) ?? '',
              groupType: group.type,
              groupName: group.typeName
            }
          ]
        })
      )

      if (isFixture.value && !selectedUid.value) {
        const linyu = contacts.value.find((c) => c.uid === '10002')
        selectedUid.value = linyu?.uid ?? contacts.value[0]?.uid ?? null
      } else {
        repairSelection()
      }
    } catch (err) {
      error.value = toErrorMessage(err)
    } finally {
      loading.value = false
    }
  }

  async function searchAddable(query: string): Promise<void> {
    searchResult.value = null
    searchError.value = null
    applyStatus.value = 'idle'
    applyError.value = null
    if (!query.trim()) return
    try {
      const result = await getPlatform().api.invoke('contacts.searchAddable', { query })
      const uid = tryIdString(result.uid)
      if (!uid) {
        searchError.value = '未找到可添加的用户或群'
        return
      }
      searchResult.value = {
        ...result,
        roomId: tryIdString(result.roomId) ?? '',
        uid,
        avatar:
          result.avatar ||
          (isFixture.value ? resolveFixtureAvatar(uid) : '') ||
          ''
      }
    } catch (err) {
      searchError.value = toErrorMessage(err)
    }
  }

  async function applyFriend(userId: UserId, remark?: string): Promise<boolean> {
    if (applyStatus.value === 'sending' || applyStatus.value === 'sent') return false
    applyStatus.value = 'sending'
    applyError.value = null
    try {
      await getPlatform().api.invoke('contacts.applyFriend', {
        userId,
        remark: remark ?? '你好，我想添加你为好友'
      })
      applyStatus.value = 'sent'
      return true
    } catch (err) {
      applyStatus.value = 'error'
      applyError.value = toErrorMessage(err)
      return false
    }
  }

  function resetApplyState(): void {
    applyStatus.value = 'idle'
    applyError.value = null
  }

  async function updateRemark(friendId: UserId, remark: string): Promise<void> {
    await getPlatform().api.invoke('contacts.remark', { friendId, remark })
    await loadContacts()
  }

  async function removeFriend(friendId: UserId): Promise<void> {
    await getPlatform().api.invoke('contacts.delete', { friendId })
    await loadContacts()
  }

  function reset(): void {
    contacts.value = []
    searchResult.value = null
    searchError.value = null
    applyStatus.value = 'idle'
    applyError.value = null
    error.value = null
    selectedUid.value = null
    searchQuery.value = ''
    category.value = 'friends'
  }

  return {
    contacts,
    enrichedContacts,
    filtered,
    groups,
    loading,
    error,
    searchQuery,
    category,
    sortMode,
    effectiveSort,
    hasRecentTimestamps,
    recentSortDisabledReason,
    selectedUid,
    selectedContact,
    tagsExpanded,
    detailExpanded,
    searchError,
    searchResult,
    applyStatus,
    applyError,
    isFixture,
    categoryCounts,
    categoryTitle,
    visibleRows,
    visibleGroups,
    listSections,
    groupRooms,
    formatRecentTime,
    tagLabelsByUid,
    tagsOf,
    saveTag,
    removeTag,
    selectContact,
    setCategory,
    setSortMode,
    clearSearch,
    clearFilters,
    repairSelection,
    loadContacts,
    searchAddable,
    applyFriend,
    resetApplyState,
    updateRemark,
    removeFriend,
    reset
  }
})
