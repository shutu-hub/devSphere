import { defineStore } from 'pinia'
import { computed, ref } from 'vue'
import type {
  FavoriteViewDto,
  ReminderStatusCode,
  ReminderViewDto
} from '../../shared/contracts'
import type { Message } from '../features/im/types'
import { messageActionService } from '../services/messageActionService'
import { formatCallRecordText } from '../utils/callRecord'

/** Server-side capability that may stay disabled (backend `im.message.action.*`). */
export type ActionCapability =
  | 'favorite'
  | 'forward'
  | 'translate'
  | 'reminder'
  | 'delete'
  | 'multiSelect'

export interface TranslationEntry {
  messageId: string
  targetLanguage: string
  translatedText: string
  sourceLanguage?: string | null
  provider?: string | null
  cached: boolean
}

export interface ReplyTarget {
  messageId: string
  roomId: string
  senderId: string
  senderName: string
  snippet: string
}

/** Snowflake-style ids must never be shown to the user as a display name. */
export function isRawId(value: string | null | undefined): boolean {
  return /^\d+$/.test((value ?? '').trim())
}

function translationKey(messageId: string, targetLanguage: string): string {
  return `${messageId}::${targetLanguage}`
}

export const useMessageActionStore = defineStore('desktop-message-action', () => {
  /* ---------------------------------------------------------------- capability */
  /** Learned from failed calls — never hard-coded switch truth. */
  const unavailable = ref<Record<string, boolean>>({})

  function isUnavailable(capability: ActionCapability): boolean {
    return Boolean(unavailable.value[capability])
  }

  function markUnavailable(capability: ActionCapability): void {
    if (unavailable.value[capability]) return
    unavailable.value = { ...unavailable.value, [capability]: true }
  }

  /* ----------------------------------------------------------------- favorites */
  const favoriteIds = ref<string[]>([])
  const favorites = ref<FavoriteViewDto[]>([])
  const favoritesCursor = ref<string | null>(null)
  const favoritesHasMore = ref(false)
  const favoritesLoading = ref(false)
  const favoritesLoaded = ref(false)

  const favoriteIdSet = computed(() => new Set(favoriteIds.value))

  function hasFavorite(messageId: string): boolean {
    return favoriteIdSet.value.has(messageId)
  }

  function addFavoriteLocal(favorite: FavoriteViewDto): void {
    if (!favoriteIds.value.includes(favorite.messageId)) {
      favoriteIds.value = [...favoriteIds.value, favorite.messageId]
    }
    favorites.value = [
      favorite,
      ...favorites.value.filter((item) => item.messageId !== favorite.messageId)
    ]
  }

  function removeFavoriteLocal(messageId: string): void {
    favoriteIds.value = favoriteIds.value.filter((id) => id !== messageId)
    favorites.value = favorites.value.filter((item) => item.messageId !== messageId)
  }

  async function loadFavorites(reset = false): Promise<void> {
    if (favoritesLoading.value) return
    if (!reset && favoritesLoaded.value && !favoritesHasMore.value) return
    favoritesLoading.value = true
    try {
      const page = await messageActionService.listFavorites(
        reset ? null : favoritesCursor.value,
        20
      )
      const merged = reset
        ? page.items
        : [...favorites.value, ...page.items.filter(
            (item) => !favorites.value.some((existing) => existing.messageId === item.messageId)
          )]
      favorites.value = merged
      favoritesCursor.value = page.nextCursor
      favoritesHasMore.value = page.hasMore
      favoritesLoaded.value = true
      const ids = new Set(favoriteIds.value)
      for (const item of merged) ids.add(item.messageId)
      favoriteIds.value = [...ids]
    } finally {
      favoritesLoading.value = false
    }
  }

  /* ----------------------------------------------------------------- reminders */
  const reminders = ref<ReminderViewDto[]>([])
  const remindersLoading = ref(false)
  /** messageId → live PENDING/FIRED reminder (bell badge in the timeline). */
  const reminderByMessage = ref<Record<string, ReminderViewDto>>({})

  async function loadReminders(status?: ReminderStatusCode): Promise<void> {
    remindersLoading.value = true
    try {
      const page = await messageActionService.listReminders(status, null, 50)
      reminders.value = page.items
      const byMessage: Record<string, ReminderViewDto> = {}
      for (const item of page.items) {
        if (item.status === 'CANCELLED' || !item.messageId) continue
        byMessage[item.messageId] = item
      }
      reminderByMessage.value = { ...reminderByMessage.value, ...byMessage }
    } finally {
      remindersLoading.value = false
    }
  }

  function reminderFor(messageId: string): ReminderViewDto | undefined {
    const found = reminderByMessage.value[messageId]
    return found && found.status !== 'CANCELLED' ? found : undefined
  }

  function setReminderLocal(reminder: ReminderViewDto): void {
    reminderByMessage.value = { ...reminderByMessage.value, [reminder.messageId]: reminder }
    reminders.value = [
      reminder,
      ...reminders.value.filter((item) => item.reminderId !== reminder.reminderId)
    ]
  }

  function clearReminderLocal(reminderId: string): void {
    const target = reminders.value.find((item) => item.reminderId === reminderId)
    if (target) {
      const { [target.messageId]: _removed, ...rest } = reminderByMessage.value
      reminderByMessage.value = rest
    }
    reminders.value = reminders.value.filter((item) => item.reminderId !== reminderId)
  }

  /* -------------------------------------------------------------- translations */
  const translations = ref<Record<string, TranslationEntry>>({})

  function getTranslation(messageId: string, targetLanguage: string): TranslationEntry | undefined {
    return translations.value[translationKey(messageId, targetLanguage)]
  }

  function setTranslation(entry: TranslationEntry): void {
    translations.value = {
      ...translations.value,
      [translationKey(entry.messageId, entry.targetLanguage)]: entry
    }
  }

  function clearTranslations(messageId: string): void {
    const next: Record<string, TranslationEntry> = {}
    for (const [key, value] of Object.entries(translations.value)) {
      if (value.messageId !== messageId) next[key] = value
    }
    translations.value = next
  }

  /* ----------------------------------------------------------------- selection */
  const selecting = ref(false)
  const selectedLocalKeys = ref<string[]>([])

  function startSelection(localKey?: string): void {
    selecting.value = true
    if (localKey && !selectedLocalKeys.value.includes(localKey)) {
      selectedLocalKeys.value = [...selectedLocalKeys.value, localKey]
    }
  }

  function isSelected(localKey: string): boolean {
    return selectedLocalKeys.value.includes(localKey)
  }

  function toggleSelected(localKey: string): void {
    selectedLocalKeys.value = selectedLocalKeys.value.includes(localKey)
      ? selectedLocalKeys.value.filter((key) => key !== localKey)
      : [...selectedLocalKeys.value, localKey]
  }

  function selectKeys(localKeys: string[]): void {
    selectedLocalKeys.value = [...new Set(localKeys)]
  }

  function clearSelection(): void {
    selecting.value = false
    selectedLocalKeys.value = []
  }

  /* ---------------------------------------------------------------- quoting */
  const replyTo = ref<ReplyTarget | null>(null)

  function setReplyTo(message: Message, fallbackSenderName?: string | null): void {
    const name =
      message.senderName?.trim() || fallbackSenderName?.trim() || message.senderId
    replyTo.value = {
      messageId: message.serverId ?? message.localKey,
      roomId: message.roomId,
      senderId: message.senderId,
      // Never surface a raw id: hide it and let the quote bar fall back to "引用消息".
      senderName: isRawId(name) ? '' : name,
      snippet: quoteSnippet(message).trim()
    }
  }

  function clearReplyTo(): void {
    replyTo.value = null
  }

  function clearReplyToIf(messageId: string): void {
    if (replyTo.value?.messageId === messageId) replyTo.value = null
  }

  function reset(): void {
    unavailable.value = {}
    favoriteIds.value = []
    favorites.value = []
    favoritesCursor.value = null
    favoritesHasMore.value = false
    favoritesLoaded.value = false
    reminders.value = []
    reminderByMessage.value = {}
    translations.value = {}
    selectedLocalKeys.value = []
    selecting.value = false
    replyTo.value = null
  }

  return {
    unavailable,
    isUnavailable,
    markUnavailable,
    favoriteIds,
    favorites,
    favoritesLoading,
    favoritesHasMore,
    hasFavorite,
    addFavoriteLocal,
    removeFavoriteLocal,
    loadFavorites,
    reminders,
    remindersLoading,
    reminderByMessage,
    reminderFor,
    setReminderLocal,
    clearReminderLocal,
    loadReminders,
    translations,
    getTranslation,
    setTranslation,
    clearTranslations,
    selecting,
    selectedLocalKeys,
    startSelection,
    isSelected,
    toggleSelected,
    selectKeys,
    clearSelection,
    replyTo,
    setReplyTo,
    clearReplyTo,
    clearReplyToIf,
    reset
  }
})

/** Short single-line quote text for the composer / quote block. */
export function quoteSnippet(message: Message): string {
  const content = message.content
  switch (content.kind) {
    case 'text':
      return content.text.slice(0, 120)
    case 'code':
      return content.code.slice(0, 120)
    case 'image':
      return content.name ? `[图片] ${content.name}` : '[图片]'
    case 'file':
      return `[文件] ${content.name}`
    case 'rich':
      return content.text.trim().slice(0, 120) || '[附件]'
    case 'call-record':
      return formatCallRecordText(content.summary, { fallback: content.summary })
    case 'recalled':
      return '原消息已撤回'
    case 'unsupported':
      return content.summary
  }
}
