import { defineStore } from 'pinia'
import { computed, ref } from 'vue'
import { getPlatform } from '../platform'
import { toErrorMessage, type NoticeDto } from '../../shared/contracts'

/**
 * Desktop notification inbox. Does not hold EventSource —
 * SSE/lifecycle belongs to platform/notice services.
 * (Web keeps legacy notificationStore.ts.)
 */
export const useImNotificationStore = defineStore('desktop-im-notification', () => {
  const items = ref<NoticeDto[]>([])
  const loading = ref(false)
  const error = ref<string | null>(null)

  const unreadCount = computed(
    () => items.value.filter((n) => Number(n.readTarget) === 0).length
  )

  const pendingFriendRequests = computed(() =>
    items.value.filter(
      (n) => n.noticeType === 3 && (n.processResult === '0' || n.processResult === 'PENDING')
    )
  )

  async function fetchNotifications(): Promise<void> {
    loading.value = true
    error.value = null
    try {
      items.value = await getPlatform().api.invoke('notifications.list', {})
    } catch (err) {
      error.value = toErrorMessage(err)
    } finally {
      loading.value = false
    }
  }

  async function markRead(noticeId: string): Promise<void> {
    await getPlatform().api.invoke('notifications.read', { noticeId })
    items.value = items.value.map((n) =>
      n.id === noticeId ? { ...n, readTarget: 1 } : n
    )
  }

  async function handle(noticeId: string, result: 1 | 2): Promise<void> {
    await getPlatform().api.invoke('notifications.handle', { noticeId, result })
    await fetchNotifications()
    // Accepting a friend creates/activates a private room — refresh list + contacts.
    if (result === 1) {
      try {
        const { useConversationStore } = await import('./conversationStore')
        const { useContactStore } = await import('./contactStore')
        await useConversationStore().refreshSnapshot()
        await useContactStore().loadContacts()
      } catch {
        // Non-fatal; user can re-enter chat to reload.
      }
    }
  }

  function reset(): void {
    items.value = []
    error.value = null
  }

  return {
    items,
    loading,
    error,
    unreadCount,
    pendingFriendRequests,
    fetchNotifications,
    markRead,
    handle,
    reset
  }
})
