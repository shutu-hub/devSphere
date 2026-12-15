import { defineStore } from 'pinia'
import { computed, ref } from 'vue'
import { toErrorMessage, type RoomId } from '../../shared/contracts'
import { getPlatform } from '../platform'
import { mapConversationDto, summarizeContent } from '../features/im/mappers'
import type { Conversation, Message } from '../features/im/types'
import {
  mergeConversationSnapshot,
  markSyncComplete,
  markSyncFailed,
  markSyncPartial,
  createInitialSyncState,
  type SyncState
} from '../features/im/sync'
import { loadDraft, loadMuted, loadPinned, saveDraft, saveMuted, savePinned, clearDraft } from '../db/repositories'

export const useConversationStore = defineStore('desktop-conversation', () => {
  const items = ref<Conversation[]>([])
  const activeRoomId = ref<RoomId | null>(null)
  const loading = ref(false)
  const error = ref<string | null>(null)
  const sync = ref<SyncState>(createInitialSyncState())
  const filter = ref<'all' | 'unread' | 'pending'>('all')
  const searchQuery = ref('')

  const sorted = computed(() => {
    const q = searchQuery.value.trim().toLowerCase()
    return items.value.filter((item) => {
      if (filter.value === 'unread' && item.unreadNum <= 0) return false
      if (filter.value === 'pending' && !item.draft) return false
      if (q && !item.name.toLowerCase().includes(q) && !item.lastContent.toLowerCase().includes(q)) {
        return false
      }
      return true
    })
  })

  const activeConversation = computed(
    () => items.value.find((c) => c.id === activeRoomId.value) ?? null
  )

  const totalUnread = computed(() =>
    items.value.reduce((sum, c) => sum + (c.muted ? 0 : c.unreadNum), 0)
  )

  function applyLocalFlags(list: Conversation[]): Conversation[] {
    const pinned = new Set(loadPinned())
    const muted = new Set(loadMuted())
    return list.map((item) => {
      const draft = loadDraft(item.id)
      return {
        ...item,
        pinned: pinned.has(item.id),
        muted: muted.has(item.id),
        draft: draft?.text
      }
    })
  }

  async function enrichFromContacts(list: Conversation[]): Promise<Conversation[]> {
    try {
      const groups = await getPlatform().api.invoke('contacts.list', {})
      const byRoom = new Map<string, { name: string; avatar: string; uid: string }>()
      for (const group of Array.isArray(groups) ? groups : []) {
        for (const friend of group.content ?? []) {
          const roomId = friend.roomId != null ? String(friend.roomId) : ''
          if (!roomId) continue
          byRoom.set(roomId, {
            name: friend.name || '',
            avatar: friend.avatar || '',
            uid: String(friend.uid ?? '')
          })
        }
      }
      return list.map((item) => {
        const hit = byRoom.get(item.id)
        if (!hit) return item
        return {
          ...item,
          name: item.name && item.name !== '未命名会话' ? item.name : hit.name || item.name,
          avatar: item.avatar || hit.avatar,
          peerUserId: item.peerUserId && item.peerUserId !== '0' ? item.peerUserId : hit.uid || item.peerUserId
        }
      })
    } catch {
      return list
    }
  }

  async function loadConversations(): Promise<void> {
    loading.value = true
    error.value = null
    try {
      const platform = getPlatform()
      const page = await platform.api.invoke('rooms.list', { page: 1, limit: 50 })
      const mapped = applyLocalFlags(
        await enrichFromContacts(page.records.map(mapConversationDto))
      )
      items.value = mergeConversationSnapshot([], mapped)
      sync.value = markSyncComplete({ ...sync.value, activeRoomId: activeRoomId.value })
    } catch (err) {
      error.value = toErrorMessage(err)
      sync.value = markSyncFailed(sync.value, error.value)
    } finally {
      loading.value = false
    }
  }

  async function refreshSnapshot(): Promise<void> {
    try {
      const page = await getPlatform().api.invoke('rooms.list', { page: 1, limit: 50 })
      const mapped = applyLocalFlags(
        await enrichFromContacts(page.records.map(mapConversationDto))
      )
      items.value = mergeConversationSnapshot(items.value, mapped)
      sync.value = markSyncComplete({ ...sync.value, activeRoomId: activeRoomId.value })
    } catch (err) {
      sync.value = markSyncPartial(
        sync.value,
        toErrorMessage(err)
      )
    }
  }

  const lastReportedRead = new Map<string, string>()
  let readTimer: ReturnType<typeof setTimeout> | null = null
  let pendingRead: { roomId: RoomId; messageSeq: string } | null = null

  function setActiveRoom(roomId: RoomId | null): void {
    activeRoomId.value = roomId
    sync.value = { ...sync.value, activeRoomId: roomId }
    if (roomId) {
      const conv = items.value.find((c) => c.id === roomId)
      if (conv && conv.unreadNum > 0) {
        upsert({ ...conv, unreadNum: 0 })
      }
    }
  }

  /** Throttled explicit read cursor for im/v1 rooms.read. */
  function reportRead(roomId: RoomId, messageSeq: string | undefined | null): void {
    if (!roomId || !messageSeq) return
    const prev = lastReportedRead.get(roomId)
    if (prev && compareSeq(prev, messageSeq) >= 0) return
    pendingRead = { roomId, messageSeq }
    if (readTimer) return
    readTimer = setTimeout(() => {
      readTimer = null
      const job = pendingRead
      pendingRead = null
      if (!job) return
      void flushRead(job.roomId, job.messageSeq)
    }, 400)
  }

  async function flushRead(roomId: RoomId, messageSeq: string): Promise<void> {
    const prev = lastReportedRead.get(roomId)
    if (prev && compareSeq(prev, messageSeq) >= 0) return
    try {
      await getPlatform().api.invoke('rooms.read', { roomId, messageSeq })
      lastReportedRead.set(roomId, messageSeq)
      const conv = items.value.find((c) => c.id === roomId)
      if (conv) {
        upsert({
          ...conv,
          unreadNum: 0,
          readSeq: messageSeq
        })
      }
    } catch {
      // Keep local unread clear; retry on next open/message.
    }
  }

  function compareSeq(a: string, b: string): number {
    try {
      const aa = BigInt(a)
      const bb = BigInt(b)
      if (aa === bb) return 0
      return aa > bb ? 1 : -1
    } catch {
      return a === b ? 0 : a > b ? 1 : -1
    }
  }

  function upsert(conversation: Conversation): void {
    const idx = items.value.findIndex((c) => c.id === conversation.id)
    if (idx >= 0) {
      const next = [...items.value]
      next[idx] = { ...next[idx], ...conversation }
      items.value = mergeConversationSnapshot([], next)
    } else {
      items.value = mergeConversationSnapshot(items.value, [conversation])
    }
  }

  function touchFromMessage(message: Message, isSelf: boolean): void {
    const existing = items.value.find((c) => c.id === message.roomId)
    if (!existing) return
    const active = activeRoomId.value === message.roomId
    const unread = isSelf || active ? existing.unreadNum : existing.unreadNum + 1
    const latestMessageSeq =
      message.messageSeq &&
      (!existing.latestMessageSeq ||
        compareSeq(message.messageSeq, existing.latestMessageSeq) > 0)
        ? message.messageSeq
        : existing.latestMessageSeq
    upsert({
      ...existing,
      lastContent: summarizeContent(message),
      activeTime: message.serverTime ?? message.createdAt,
      unreadNum: unread,
      latestMessageSeq
    })
    if (active && message.messageSeq) {
      reportRead(message.roomId, message.messageSeq)
    }
  }

  function setDraft(roomId: RoomId, text: string): void {
    if (!text) {
      clearDraft(roomId)
    } else {
      saveDraft({ roomId, text, updatedAt: Date.now() })
    }
    const existing = items.value.find((c) => c.id === roomId)
    if (existing) upsert({ ...existing, draft: text || undefined })
  }

  function togglePinned(roomId: RoomId): void {
    const pinned = new Set(loadPinned())
    if (pinned.has(roomId)) pinned.delete(roomId)
    else pinned.add(roomId)
    savePinned([...pinned])
    const existing = items.value.find((c) => c.id === roomId)
    if (existing) upsert({ ...existing, pinned: pinned.has(roomId) })
  }

  function toggleMuted(roomId: RoomId): void {
    const muted = new Set(loadMuted())
    if (muted.has(roomId)) muted.delete(roomId)
    else muted.add(roomId)
    saveMuted([...muted])
    const existing = items.value.find((c) => c.id === roomId)
    if (existing) upsert({ ...existing, muted: muted.has(roomId) })
  }

  function reset(): void {
    items.value = []
    activeRoomId.value = null
    error.value = null
    sync.value = createInitialSyncState()
  }

  return {
    items,
    sorted,
    activeRoomId,
    activeConversation,
    totalUnread,
    loading,
    error,
    sync,
    filter,
    searchQuery,
    loadConversations,
    refreshSnapshot,
    setActiveRoom,
    upsert,
    touchFromMessage,
    reportRead,
    setDraft,
    togglePinned,
    toggleMuted,
    reset
  }
})
