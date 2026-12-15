<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from 'vue'
import { useRouter } from 'vue-router'
import { chatClient } from '../../features/im/chatClient'
import { sendOutbound } from '../../features/im/imRuntime'
import {
  buildMessageActionItems,
  formatRecallError,
  getCopyableText,
  MESSAGE_ACTION_COPY,
  prefersActionSheet,
  type MessageActionId,
  type MessageActionItem
} from '../../features/im/messageActions'
import type { Message, MessageContent } from '../../features/im/types'
import { getPlatform } from '../../platform'
import {
  describeMessageActionError,
  MessageActionError,
  messageActionService
} from '../../services/messageActionService'
import webRTCService from '../../services/WebRTCService'
import { useConversationStore } from '../../stores/conversationStore'
import { useGroupStore } from '../../stores/groupStore'
import { useMessageStore } from '../../stores/messageStore'
import {
  useMessageActionStore,
  type ActionCapability
} from '../../stores/messageActionStore'
import { useSessionStore } from '../../stores/sessionStore'
import { useUiStore } from '../../stores/uiStore'
import AppButton from '../ui/AppButton.vue'
import AppDialog from '../ui/AppDialog.vue'
import AppState from '../ui/AppState.vue'
import ChatHeader from './ChatHeader.vue'
import ForwardDialog from './ForwardDialog.vue'
import HistorySearchPanel from './HistorySearchPanel.vue'
import ImageGallery from './ImageGallery.vue'
import MessageActionMenu from './MessageActionMenu.vue'
import MessageComposer from './MessageComposer.vue'
import MessageSelectionToolbar from './MessageSelectionToolbar.vue'
import MessageTimeline from './MessageTimeline.vue'
import QuoteBar from './QuoteBar.vue'
import ReminderPicker from './ReminderPicker.vue'

const props = defineProps<{
  roomId: string | null
  showBack?: boolean
}>()

const emit = defineEmits<{
  toggleInfo: []
  back: []
}>()

const conversations = useConversationStore()
const messages = useMessageStore()
const session = useSessionStore()
const ui = useUiStore()
const groups = useGroupStore()
const actions = useMessageActionStore()
const platform = getPlatform()
const router = useRouter()
const showSearch = ref(false)
const searchKeyword = ref('')
const galleryUrls = ref<string[]>([])
const galleryIndex = ref(0)
const enlargeText = ref<string | null>(null)
const chatBoxRef = ref<HTMLElement | null>(null)

/* Message-action dialogs / transient state. */
const translationLang = ref(defaultTargetLanguage())
const forwardOpen = ref(false)
const forwardMessageIds = ref<string[]>([])
const forwardSubmitting = ref(false)
const reminderOpen = ref(false)
const reminderTargetKey = ref<string | null>(null)
const reminderSubmitting = ref(false)
const deleteTargetKey = ref<string | null>(null)
const deleteBatchMode = ref(false)
const deleting = ref(false)

const MAX_BATCH = 100
const MAX_FORWARD_TARGETS = 10

function defaultTargetLanguage(): string {
  const raw = typeof navigator !== 'undefined' ? navigator.language || '' : ''
  const lang = raw.toLowerCase()
  if (lang.startsWith('en')) return 'en'
  if (lang.startsWith('ja')) return 'ja'
  // Translating zh → zh-CN is a no-op; default to English for Chinese UI.
  return lang.startsWith('zh') ? 'en' : 'zh-CN'
}

const actionMenuOpen = ref(false)
const actionMenuMode = ref<'desktop' | 'sheet'>('desktop')
const actionMenuItems = ref<MessageActionItem[]>([])
const actionMenuPos = ref({ x: 0, y: 0 })
const actionMenuAnchor = ref<{
  left: number
  top: number
  right: number
  bottom: number
  width: number
  height: number
} | null>(null)
const actionLocalKey = ref<string | null>(null)

const conversation = computed(() =>
  props.roomId ? conversations.items.find((c) => c.id === props.roomId) ?? null : null
)

const roomMessages = computed(() =>
  props.roomId ? messages.roomMessages(props.roomId) : []
)

const selfId = computed(() => session.snapshot.user?.id ?? '')
const selfName = computed(() => session.snapshot.user?.displayName?.trim() || undefined)
const selfAvatar = computed(() => session.snapshot.user?.avatarUrl?.trim() || undefined)

/** localKey → cached translation for the active target language. */
const translationsByKey = computed(() => {
  const out: Record<
    string,
    { text: string; provider?: string | null; cached: boolean; language: string }
  > = {}
  for (const message of roomMessages.value) {
    if (!message.serverId) continue
    const entry = actions.getTranslation(message.serverId, translationLang.value)
    if (!entry) continue
    out[message.localKey] = {
      text: entry.translatedText,
      provider: entry.provider,
      cached: entry.cached,
      language: entry.targetLanguage
    }
  }
  return out
})

/** messageId (= serverId) → pending reminder ISO time. */
const reminderMap = computed(() => {
  const out: Record<string, string> = {}
  for (const [messageId, reminder] of Object.entries(actions.reminderByMessage)) {
    if (reminder.status !== 'PENDING' || !reminder.remindAt) continue
    out[messageId] = reminder.remindAt
  }
  return out
})

const reminderTarget = computed(() =>
  reminderTargetKey.value ? messages.getMessage(reminderTargetKey.value) ?? null : null
)

const reminderExisting = computed(() => {
  const target = reminderTarget.value
  return target?.serverId ? actions.reminderFor(target.serverId) : undefined
})

const selectedServerIds = computed(() =>
  actions.selectedLocalKeys
    .map((key) => messages.getMessage(key)?.serverId)
    .filter((id): id is string => Boolean(id))
)

const selectedCount = computed(() => actions.selectedLocalKeys.length)

/** Private chat only — conversation.avatar is the peer; groups use group avatar. */
const peerAvatar = computed(() => {
  const conv = conversation.value
  if (!conv || conv.type === 1) return undefined
  return conv.avatar?.trim() || undefined
})
const peerName = computed(() => {
  const conv = conversation.value
  if (!conv || conv.type === 1) return undefined
  return conv.name?.trim() || undefined
})

/** Standalone history window caption, mirroring the reference client. */
const searchTitle = computed(() => `与“${conversation.value?.name || '会话'}”的聊天记录`)

const subtitle = computed(() => {
  if (!conversation.value) return ''
  if (conversation.value.type === 1) {
    return `${conversation.value.memberCount ?? 0} 位成员`
  }
  return '私聊'
})

/** Fixture-only visual samples — never attach to real rooms. */
const fixtureSuggestion = computed(() =>
  platform.kind === 'fixture' && props.roomId
    ? '建议：@陈默 确认边界处理（仅你可见 · 演示样例）'
    : null
)

const chatBoundary = computed(() => {
  const el = chatBoxRef.value
  if (!el) return null
  const rect = el.getBoundingClientRect()
  return {
    left: rect.left,
    top: rect.top,
    right: rect.right,
    bottom: rect.bottom
  }
})

function closeActionMenu(): void {
  actionMenuOpen.value = false
  actionLocalKey.value = null
  actionMenuItems.value = []
  actionMenuAnchor.value = null
}

function resetTransientUi(): void {
  closeActionMenu()
  showSearch.value = false
  searchKeyword.value = ''
  galleryUrls.value = []
  galleryIndex.value = 0
  enlargeText.value = null
  forwardOpen.value = false
  reminderOpen.value = false
  reminderTargetKey.value = null
  deleteTargetKey.value = null
  deleteBatchMode.value = false
  actions.clearSelection()
}

function onGlobalKeydown(event: KeyboardEvent): void {
  if (event.key !== 'Escape') return
  if (actions.selecting) {
    actions.clearSelection()
    event.preventDefault()
  }
}

onMounted(() => {
  window.addEventListener('keydown', onGlobalKeydown)
  void actions.loadFavorites().catch(() => undefined)
  void actions.loadReminders('PENDING').catch(() => undefined)
})

onUnmounted(() => {
  window.removeEventListener('keydown', onGlobalKeydown)
})

function openPreview(url: string): void {
  galleryUrls.value = [url]
  galleryIndex.value = 0
}

function openGallery(payload: { urls: string[]; index: number }): void {
  const urls = payload.urls.filter(Boolean)
  if (!urls.length) return
  galleryUrls.value = urls
  galleryIndex.value = Math.min(Math.max(payload.index, 0), urls.length - 1)
}

function closeGallery(): void {
  galleryUrls.value = []
  galleryIndex.value = 0
}

/** Avatar click: own avatar → settings, anyone else → their profile page. */
function openProfile(payload: { userId: string; name?: string; avatar?: string }): void {
  const { userId, name, avatar } = payload
  if (!userId || !router) return
  closeActionMenu()
  if (userId === selfId.value) {
    void router.push('/settings')
    return
  }
  // Carry the name/avatar we already render so the page has content even when
  // the backend has no profile for that account.
  const query: Record<string, string> = {}
  if (name) query.name = name
  if (avatar) query.avatar = avatar
  void router.push({
    path: `/people/${encodeURIComponent(userId)}`,
    query
  })
}

watch(
  () => props.roomId,
  async (roomId) => {
    resetTransientUi()
    if (!roomId) return
    const page = messages.ensureHistory(roomId)
    if (!messages.roomMessages(roomId).length && !page.loading) {
      await messages.loadHistory(roomId, { reset: true })
    }
    const seq =
      messages.maxMessageSeq(roomId) ||
      conversations.items.find((c) => c.id === roomId)?.latestMessageSeq
    conversations.reportRead(roomId, seq)
  },
  { immediate: true }
)

async function onSend(content: MessageContent): Promise<void> {
  const conv = conversation.value
  const user = session.snapshot.user
  if (!conv || !user || !props.roomId) return

  const targetId = conv.type === 1 ? conv.id : conv.peerUserId || conv.id
  const roomType = (conv.type === 1 ? 1 : 2) as 1 | 2

  const quoted = actions.replyTo
  const replyTo = quoted && content.kind !== 'recalled'
    ? {
        replyToMessageId: quoted.messageId,
        replyPreview: {
          messageId: quoted.messageId,
          fromUserId: quoted.senderId,
          kind: null,
          snippet: quoted.snippet,
          recalled: false,
          deleted: false
        }
      }
    : {}

  const message = await chatClient.enqueueAndSend({
    roomId: props.roomId,
    targetId,
    roomType,
    content,
    selfId: user.id,
    selfName: user.displayName,
    selfAvatar: user.avatarUrl,
    ...replyTo
  })
  conversations.setDraft(props.roomId, '')
  actions.clearReplyTo()
  await sendOutbound(message, targetId, roomType)
}

/* ---------------------------------------------------------------------------
 * Audio / video calls — server session (POST /calls) + WS signaling.
 * ------------------------------------------------------------------------- */

async function onCall(type: 'audio' | 'video'): Promise<void> {
  const conv = conversation.value
  if (!conv) return

  if (platform.kind === 'fixture') {
    ui.pushToast('演示模式不支持音视频通话', 'info')
    return
  }

  if (conv.type === 1) {
    // Group call: create the GROUP session, then offer every member (mesh).
    await groups.loadGroup(conv.id).catch(() => undefined)
    const selfUserId = selfId.value
    const invitees = groups.members
      .filter((member) => String(member.uid) !== selfUserId)
      .map((member) => ({
        id: String(member.uid),
        name: member.username,
        avatar: member.avatar
      }))

    await webRTCService.startCall(
      conv.id,
      { id: conv.id, name: conv.name, avatar: conv.avatar },
      type,
      'group'
    )
    if (invitees.length) void webRTCService.inviteUsers(invitees)
    return
  }

  const peerId = conv.peerUserId && conv.peerUserId !== '0' ? conv.peerUserId : ''
  if (!peerId) {
    ui.pushToast('无法确定对方账号，暂时无法发起通话', 'error')
    return
  }

  await webRTCService.startCall(
    peerId,
    { id: peerId, name: conv.name, avatar: conv.avatar },
    type,
    'p2p'
  )
}

async function onRetry(localKey: string): Promise<void> {
  const item = await chatClient.retry(localKey)
  const existing = messages.getMessage(localKey)
  if (!item || !existing) return
  messages.markRetry(localKey)
  messages.markSending(localKey)
  await sendOutbound(
    { ...existing, state: 'queued', clientMessageId: item.clientMessageId },
    item.targetId,
    item.roomType
  )
}

function onDraft(text: string): void {
  if (!props.roomId) return
  conversations.setDraft(props.roomId, text)
}

async function onDownload(payload: {
  url?: string
  name?: string
  attachmentId?: string
  roomId?: string
}): Promise<void> {
  if (!platform.files) return
  await platform.files.download({
    url: payload.url,
    roomId: payload.roomId,
    attachmentId: payload.attachmentId,
    suggestedName: payload.name
  })
}

function onOpenActions(payload: {
  localKey: string
  x: number
  y: number
  anchorRect: {
    left: number
    top: number
    right: number
    bottom: number
    width: number
    height: number
  }
  pointerType: 'mouse' | 'touch'
}): void {
  const msg = messages.getMessage(payload.localKey)
  if (!msg) return
  // Multi-select swallows the context menu (doc §7).
  if (actions.selecting) return
  const items = applyCapabilityLocks(
    buildMessageActionItems(msg, selfId.value, Date.now(), {
      favorited: msg.serverId ? actions.hasFavorite(msg.serverId) : false
    })
  )
  if (!items.length) return

  // Replace any open menu in one pass so only one menu exists.
  actionLocalKey.value = payload.localKey
  actionMenuItems.value = items
  actionMenuPos.value = { x: payload.x, y: payload.y }
  actionMenuAnchor.value = payload.anchorRect
  actionMenuMode.value =
    payload.pointerType === 'touch' || prefersActionSheet() ? 'sheet' : 'desktop'
  actionMenuOpen.value = true
}

async function copyText(text: string): Promise<void> {
  try {
    await navigator.clipboard.writeText(text)
    ui.pushToast(MESSAGE_ACTION_COPY.copied, 'success')
  } catch {
    ui.pushToast(MESSAGE_ACTION_COPY.copyFail, 'error')
  }
}

function reeditSource(content: MessageContent): string | undefined {
  if (content.kind === 'text') return content.text
  if (content.kind === 'code') return content.code
  if (content.kind === 'rich') return content.text || undefined
  return undefined
}

async function recallNow(localKey: string): Promise<void> {
  if (!props.roomId) return
  const msg = messages.getMessage(localKey)
  if (!msg?.serverId) return
  if (msg.content.kind === 'recalled') return
  if (messages.isRecalling(msg.serverId)) return

  const isSelf = msg.senderId === selfId.value
  try {
    await messages.recallRemote(props.roomId, msg.serverId, {
      placeholder: isSelf
        ? MESSAGE_ACTION_COPY.recalledBySelf
        : MESSAGE_ACTION_COPY.recalledPlaceholder,
      reeditText: isSelf ? reeditSource(msg.content) : undefined
    })
    // Recalled messages must not keep a stale translation or quote.
    actions.clearTranslations(msg.serverId)
    actions.clearReplyToIf(msg.serverId)
  } catch (error) {
    ui.pushToast(formatRecallError(error), 'error')
  }
}

function onReedit(text: string): void {
  if (!props.roomId) return
  conversations.setDraft(props.roomId, text)
}

/* ---------------------------------------------------------------------------
 * Message actions — real im/v1 calls, per docs/im/message-actions-frontend-prompt.md
 * ------------------------------------------------------------------------- */

/** Grey out items whose backend switch is already known to be off. */
function applyCapabilityLocks(items: MessageActionItem[]): MessageActionItem[] {
  const capabilityMap: Partial<Record<MessageActionId, ActionCapability>> = {
    translate: 'translate',
    forward: 'forward',
    favorite: 'favorite',
    remind: 'reminder',
    delete: 'delete'
  }
  return items.map((item) => {
    const capability = capabilityMap[item.id]
    if (!capability || !actions.isUnavailable(capability)) return item
    return { ...item, disabled: true, disabledReason: MESSAGE_ACTION_COPY.capabilityLocked }
  })
}

function handleActionError(error: unknown, capability?: ActionCapability): void {
  const code = error instanceof MessageActionError ? error.code : ''
  if (
    capability &&
    (code === 'SERVICE_UNAVAILABLE' ||
      code === 'TRANSLATION_DISABLED' ||
      code === 'TRANSLATION_UNAVAILABLE')
  ) {
    actions.markUnavailable(capability)
  }
  ui.pushToast(describeMessageActionError(error), 'error')
}

async function translateMessage(message: Message): Promise<void> {
  if (!message.serverId) {
    ui.pushToast('消息尚未同步，暂时无法翻译', 'info')
    return
  }
  const language = translationLang.value
  if (actions.getTranslation(message.serverId, language)) return
  try {
    const result = await messageActionService.translate(
      message.roomId,
      message.serverId,
      language
    )
    actions.setTranslation({
      messageId: result.messageId || message.serverId,
      targetLanguage: result.targetLanguage || language,
      translatedText: result.translatedText,
      sourceLanguage: result.sourceLanguage,
      provider: result.provider,
      cached: result.cached
    })
    ui.pushToast('已翻译，可在气泡内切换原文/译文', 'success')
  } catch (error) {
    handleActionError(error, 'translate')
  }
}

async function toggleFavorite(message: Message): Promise<void> {
  if (!message.serverId) {
    ui.pushToast('消息尚未同步，暂时无法收藏', 'info')
    return
  }
  try {
    if (actions.hasFavorite(message.serverId)) {
      await messageActionService.unfavorite(message.serverId)
      actions.removeFavoriteLocal(message.serverId)
      ui.pushToast(MESSAGE_ACTION_COPY.favoriteRemoved, 'success')
    } else {
      const favorite = await messageActionService.favorite(message.roomId, message.serverId)
      actions.addFavoriteLocal(favorite)
      ui.pushToast(MESSAGE_ACTION_COPY.favoriteAdded, 'success')
    }
  } catch (error) {
    handleActionError(error, 'favorite')
  }
}

/* --------------------------------------------------------------- forwarding */
function closeForward(): void {
  forwardOpen.value = false
  forwardMessageIds.value = []
}

function closeReminder(): void {
  reminderOpen.value = false
  reminderTargetKey.value = null
}

function openForward(messageIds: string[]): void {
  const valid = messageIds.filter(Boolean).slice(0, MAX_BATCH)
  if (!valid.length) {
    ui.pushToast('消息尚未同步，暂时无法转发', 'info')
    return
  }
  forwardMessageIds.value = valid
  forwardOpen.value = true
}

async function submitForward(roomIds: string[]): Promise<void> {
  if (!props.roomId) return
  if (roomIds.length > MAX_FORWARD_TARGETS) {
    ui.pushToast(`最多选择 ${MAX_FORWARD_TARGETS} 个会话`, 'error')
    return
  }
  forwardSubmitting.value = true
  try {
    const result = await messageActionService.forward(
      props.roomId,
      forwardMessageIds.value,
      roomIds
    )
    const succeeded = result.results.filter((item) => !item.error)
    if (succeeded.length) {
      ui.pushToast(`已转发到 ${succeeded.length} 个会话`, 'success')
    }
    for (const item of result.results) {
      if (!item.error) continue
      ui.pushToast(
        describeMessageActionError(
          new MessageActionError(item.error, item.error || '转发失败')
        ),
        'error'
      )
    }
    if (result.skipped.length) {
      const notFound = result.skipped.filter((item) => item.reason === 'MESSAGE_NOT_FOUND').length
      const unsupported = result.skipped.filter((item) => item.reason === 'UNSUPPORTED_KIND').length
      const other = result.skipped.length - notFound - unsupported
      const parts: string[] = []
      if (notFound) parts.push(`${notFound} 条已失效`)
      if (unsupported) parts.push(`${unsupported} 条类型不支持`)
      if (other > 0) parts.push(`${other} 条未转发`)
      ui.pushToast(`${result.skipped.length} 条消息未转发（${parts.join('、')}）`, 'info')
    }
    forwardOpen.value = false
    forwardMessageIds.value = []
    actions.clearSelection()
    await conversations.refreshSnapshot()
  } catch (error) {
    handleActionError(error, 'forward')
  } finally {
    forwardSubmitting.value = false
  }
}

/* ----------------------------------------------------------------- reminders */
function openReminder(message: Message): void {
  reminderTargetKey.value = message.localKey
  reminderOpen.value = true
}

async function submitReminder(remindAtIso: string): Promise<void> {
  const target = reminderTarget.value
  if (!target?.serverId) {
    ui.pushToast('消息尚未同步，暂时无法设置提醒', 'info')
    return
  }
  reminderSubmitting.value = true
  try {
    const reminder = await messageActionService.createReminder(
      target.roomId,
      target.serverId,
      remindAtIso
    )
    actions.setReminderLocal(reminder)
    ui.pushToast('已设置提醒', 'success')
    reminderOpen.value = false
    reminderTargetKey.value = null
  } catch (error) {
    handleActionError(error, 'reminder')
  } finally {
    reminderSubmitting.value = false
  }
}

async function cancelReminder(reminderId: string): Promise<void> {
  reminderSubmitting.value = true
  try {
    await messageActionService.cancelReminder(reminderId)
    actions.clearReminderLocal(reminderId)
    ui.pushToast('已取消提醒', 'success')
    reminderOpen.value = false
    reminderTargetKey.value = null
  } catch (error) {
    handleActionError(error, 'reminder')
  } finally {
    reminderSubmitting.value = false
  }
}

/* ------------------------------------------------------------------ deletion */
function askDelete(message: Message): void {
  deleteBatchMode.value = false
  deleteTargetKey.value = message.localKey
}

function askBatchDelete(): void {
  if (!selectedCount.value) {
    ui.pushToast('请先选择消息', 'info')
    return
  }
  deleteBatchMode.value = true
  deleteTargetKey.value = null
}

function closeDeleteDialog(): void {
  deleteTargetKey.value = null
  deleteBatchMode.value = false
}

async function confirmDelete(): Promise<void> {
  if (!props.roomId) return
  deleting.value = true
  try {
    if (deleteBatchMode.value) {
      const localKeys = actions.selectedLocalKeys.slice(0, MAX_BATCH)
      const ids = localKeys
        .map((key) => messages.getMessage(key)?.serverId)
        .filter((id): id is string => Boolean(id))
      if (!ids.length) {
        ui.pushToast('所选消息尚未同步', 'info')
        return
      }
      const result = await messageActionService.batchDelete(props.roomId, ids)
      for (const id of [...result.deleted, ...result.missing]) {
        messages.deleteByServerId(id)
      }
      const parts: string[] = []
      if (result.missing.length) parts.push(`${result.missing.length} 条已失效`)
      if (result.denied.length) parts.push(`${result.denied.length} 条无权限`)
      ui.pushToast(
        parts.length
          ? `已删除 ${result.deleted.length} 条，${parts.join('、')}`
          : `已删除 ${result.deleted.length} 条`,
        parts.length ? 'info' : 'success'
      )
      actions.clearSelection()
    } else if (deleteTargetKey.value) {
      const target = messages.getMessage(deleteTargetKey.value)
      if (!target) return
      if (target.serverId) {
        await messageActionService.deleteMessage(props.roomId, target.serverId)
      }
      messages.deleteLocal(target.localKey)
      ui.pushToast('已删除', 'success')
    }
    // Conversation summary falls back to the previous visible message.
    await conversations.refreshSnapshot()
  } catch (error) {
    handleActionError(error, 'delete')
  } finally {
    deleting.value = false
    closeDeleteDialog()
  }
}

/* ------------------------------------------------------------------ locating */
async function locateMessageById(messageId: string): Promise<void> {
  if (!props.roomId) return
  let found = messages.findByServerId(messageId)
  let guard = 0
  while (!found && guard < 10) {
    const page = messages.ensureHistory(props.roomId)
    if (!page.hasMore || page.loading) break
    await messages.loadHistory(props.roomId)
    found = messages.findByServerId(messageId)
    guard += 1
  }
  if (!found) {
    ui.pushToast('未在当前记录中找到该消息', 'info')
    return
  }
  await nextTick()
  const el = chatBoxRef.value?.querySelector<HTMLElement>(
    `[data-local-key="${found.localKey}"]`
  )
  if (!el) {
    ui.pushToast('未在当前记录中找到该消息', 'info')
    return
  }
  el.scrollIntoView({ block: 'center', behavior: 'smooth' })
  el.classList.add('is-located')
  window.setTimeout(() => el.classList.remove('is-located'), 2200)
}

/* ---------------------------------------------------------------- multi-select */
function onToggleSelect(localKey: string): void {
  actions.toggleSelected(localKey)
}

function onSelectAllVisible(): void {
  const keys = roomMessages.value.slice(-MAX_BATCH).map((message) => message.localKey)
  actions.selectKeys(keys)
}

async function favoriteSelected(): Promise<void> {
  const ids = selectedServerIds.value.slice(0, MAX_BATCH)
  if (!ids.length) {
    ui.pushToast('所选消息尚未同步', 'info')
    return
  }
  let done = 0
  for (const id of ids) {
    const message = messages.findByServerId(id)
    if (!message) continue
    try {
      const favorite = await messageActionService.favorite(message.roomId, id)
      actions.addFavoriteLocal(favorite)
      done += 1
    } catch (error) {
      handleActionError(error, 'favorite')
      break
    }
  }
  if (done) ui.pushToast(`已收藏 ${done} 条`, 'success')
}

async function onActionSelect(id: MessageActionId): Promise<void> {
  const localKey = actionLocalKey.value
  const msg = localKey ? messages.getMessage(localKey) : undefined
  const selected = actionMenuItems.value.find((item) => item.id === id)

  if (selected?.disabled) {
    ui.pushToast(selected.disabledReason || MESSAGE_ACTION_COPY.comingSoon, 'info')
    closeActionMenu()
    return
  }

  closeActionMenu()
  if (!msg) return

  switch (id) {
    case 'copy':
    case 'viewRecalled': {
      const text = getCopyableText(msg.content)
      if (text) await copyText(text)
      break
    }
    case 'enlarge': {
      if (msg.content.kind === 'image') {
        if (msg.content.url) openPreview(msg.content.url)
        break
      }
      const text = getCopyableText(msg.content)
      if (text) enlargeText.value = text
      break
    }
    case 'translate':
      await translateMessage(msg)
      break
    case 'search': {
      const selection = window.getSelection()?.toString().trim() ?? ''
      searchKeyword.value = selection.slice(0, 60)
      showSearch.value = true
      break
    }
    case 'forward':
      openForward(msg.serverId ? [msg.serverId] : [])
      break
    case 'favorite':
      await toggleFavorite(msg)
      break
    case 'multiSelect':
      actions.startSelection(msg.localKey)
      break
    case 'remind':
      openReminder(msg)
      break
    case 'quote':
      actions.setReplyTo(
        msg,
        msg.senderId === selfId.value ? selfName.value : peerName.value
      )
      break
    case 'delete':
      askDelete(msg)
      break
    case 'previewImage': {
      if (msg.content.kind === 'image' && msg.content.url) {
        openPreview(msg.content.url)
      } else if (msg.content.kind === 'rich') {
        const urls = msg.content.attachments
          .filter((item) => item.kind === 'image' && item.url)
          .map((item) => item.url)
        if (urls.length) openGallery({ urls, index: 0 })
      }
      break
    }
    case 'saveImage': {
      if (msg.content.kind === 'image') {
        await onDownload({
          url: msg.content.url,
          name: msg.content.name || 'image',
          attachmentId: msg.content.attachmentId,
          roomId: msg.roomId
        })
      } else if (msg.content.kind === 'rich') {
        const image = msg.content.attachments.find((item) => item.kind === 'image')
        if (image) {
          await onDownload({
            url: image.url,
            name: image.name,
            attachmentId: image.attachmentId,
            roomId: msg.roomId
          })
        }
      }
      break
    }
    case 'openFile':
    case 'download': {
      if (msg.content.kind === 'file') {
        await onDownload({
          url: msg.content.url,
          name: msg.content.name,
          attachmentId: msg.content.attachmentId,
          roomId: msg.roomId
        })
      } else if (msg.content.kind === 'rich') {
        const file = msg.content.attachments.find((item) => item.kind === 'file')
        if (file) {
          await onDownload({
            url: file.url,
            name: file.name,
            attachmentId: file.attachmentId,
            roomId: msg.roomId
          })
        }
      }
      break
    }
    case 'recall':
      void recallNow(msg.localKey)
      break
    default:
      ui.pushToast(MESSAGE_ACTION_COPY.comingSoon, 'info')
      break
  }
}
</script>

<template>
  <section ref="chatBoxRef" class="chat-box">
    <AppState
      v-if="!roomId"
      status="empty"
      title="选择一个会话"
      description="从左侧列表打开私聊或群聊"
    />
    <template v-else>
      <ChatHeader
        :title="conversation?.name || '会话'"
        :subtitle="subtitle"
        :show-back="showBack"
        :call-disabled="!conversation"
        @search="showSearch = true"
        @toggle-info="emit('toggleInfo')"
        @back="emit('back')"
        @call="onCall"
      />
      <HistorySearchPanel
        :open="showSearch"
        :room-id="roomId ?? ''"
        :title="searchTitle"
        :initial-keyword="searchKeyword"
        @close="showSearch = false"
        @locate="locateMessageById"
      />
      <MessageSelectionToolbar
        v-if="actions.selecting"
        :selected-count="selectedCount"
        :total-count="roomMessages.length"
        :max-count="MAX_BATCH"
        @select-all="onSelectAllVisible"
        @delete="askBatchDelete"
        @forward="openForward(selectedServerIds)"
        @favorite="favoriteSelected"
        @exit="actions.clearSelection"
      />
      <MessageTimeline
        :room-id="roomId"
        :self-id="selfId"
        :self-avatar="selfAvatar"
        :self-name="selfName"
        :peer-avatar="peerAvatar"
        :peer-name="peerName"
        :messages="roomMessages"
        :selecting="actions.selecting"
        :selected-keys="actions.selectedLocalKeys"
        :reminders="reminderMap"
        :translations="translationsByKey"
        @retry="onRetry"
        @reedit="onReedit"
        @download="onDownload"
        @preview="openPreview"
        @preview-gallery="openGallery"
        @open-profile="openProfile"
        @open-actions="onOpenActions"
        @menu-dismiss="closeActionMenu"
        @toggle-select="onToggleSelect"
        @locate-quote="locateMessageById"
      />
      <MessageComposer
        :room-id="roomId"
        :draft="conversation?.draft"
        :suggestion="fixtureSuggestion"
        @send="onSend"
        @draft="onDraft"
      >
        <template v-if="actions.replyTo" #quote>
          <QuoteBar :target="actions.replyTo" @close="actions.clearReplyTo" />
        </template>
      </MessageComposer>
    </template>

    <MessageActionMenu
      :open="actionMenuOpen"
      :mode="actionMenuMode"
      :items="actionMenuItems"
      :x="actionMenuPos.x"
      :y="actionMenuPos.y"
      :boundary="chatBoundary"
      :anchor-rect="actionMenuAnchor"
      @close="closeActionMenu"
      @select="onActionSelect"
    />

    <AppDialog
      :open="Boolean(enlargeText)"
      title="放大阅读"
      @close="enlargeText = null"
    >
      <p class="enlarge-text">{{ enlargeText }}</p>
      <template #footer>
        <div class="recall-confirm-actions">
          <AppButton variant="secondary" @click="enlargeText = null">关闭</AppButton>
        </div>
      </template>
    </AppDialog>

    <ForwardDialog
      :open="forwardOpen"
      :source-room-id="roomId"
      :message-count="forwardMessageIds.length"
      :submitting="forwardSubmitting"
      @close="closeForward"
      @submit="submitForward"
    />

    <ReminderPicker
      :open="reminderOpen"
      :reminder-id="reminderExisting?.reminderId"
      :reminder-label="reminderExisting?.remindAt"
      :submitting="reminderSubmitting"
      @close="closeReminder"
      @submit="submitReminder"
      @cancel="cancelReminder"
    />

    <AppDialog
      :open="Boolean(deleteTargetKey) || deleteBatchMode"
      :title="MESSAGE_ACTION_COPY.deleteTitle"
      @close="closeDeleteDialog"
    >
      <p class="delete-confirm-text">
        {{
          deleteBatchMode
            ? `确定删除已选的 ${selectedCount} 条消息吗？`
            : '确定删除这条消息吗？'
        }}
      </p>
      <p class="delete-confirm-hint">{{ MESSAGE_ACTION_COPY.deleteConfirm }}</p>
      <template #footer>
        <div class="recall-confirm-actions">
          <AppButton variant="secondary" @click="closeDeleteDialog">取消</AppButton>
          <AppButton variant="danger" :loading="deleting" @click="confirmDelete">
            {{ MESSAGE_ACTION_COPY.deleteConfirmAction }}
          </AppButton>
        </div>
      </template>
    </AppDialog>

    <ImageGallery
      v-if="galleryUrls.length"
      :urls="galleryUrls"
      :index="galleryIndex"
      @close="closeGallery"
      @update:index="galleryIndex = $event"
    />
  </section>
</template>

<style scoped>
.chat-box {
  display: flex;
  flex-direction: column;
  min-height: 0;
  min-width: 0;
  height: 100%;
  background: var(--ds-chat-panel-bg);
  position: relative;
  overflow: hidden;
}

.recall-confirm-text,
.delete-confirm-text,
.enlarge-text {
  margin: 0;
  font-size: 14px;
  line-height: 1.6;
  color: var(--ds-color-ink);
  white-space: pre-wrap;
  word-break: break-word;
  max-height: min(60vh, 480px);
  overflow: auto;
}

.delete-confirm-hint {
  margin: 8px 0 0;
  font-size: 12px;
  color: var(--ds-color-muted);
}

.recall-confirm-actions {
  display: flex;
  justify-content: flex-end;
  gap: 10px;
  width: 100%;
}

</style>
