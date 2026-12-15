import { defineStore } from 'pinia'
import { computed, ref } from 'vue'
import { toErrorMessage, type RoomId } from '../../shared/contracts'
import { getPlatform } from '../platform'
import { mapMessageDto } from '../features/im/mappers'
import {
  clearRichContentForRoom,
  hydrateRichContent
} from '../features/im/richContentCache'
import {
  createEmptyMessageIndexes,
  listRoomMessages,
  messageReducer
} from '../features/im/messageReducer'
import {
  beginHistoryRequest,
  completeHistoryRequest,
  createHistoryPageState,
  failHistoryRequest
} from '../features/im/sync'
import type { HistoryPageState, Message, MessageAction, MessageIndexes } from '../features/im/types'
import { useMessageActionStore } from './messageActionStore'

export const useMessageStore = defineStore('desktop-message', () => {
  const indexes = ref<MessageIndexes>(createEmptyMessageIndexes())
  const historyByRoom = ref<Record<string, HistoryPageState>>({})
  const generation = ref(0)

  function roomMessages(roomId: RoomId): Message[] {
    return listRoomMessages(indexes.value, roomId)
  }

  const activeMessages = computed(() => {
    return (roomId: RoomId | null) => (roomId ? roomMessages(roomId) : [])
  })

  function dispatch(action: MessageAction): void {
    indexes.value = messageReducer(indexes.value, action)
  }

  function ensureHistory(roomId: RoomId): HistoryPageState {
    if (!historyByRoom.value[roomId]) {
      historyByRoom.value = {
        ...historyByRoom.value,
        [roomId]: createHistoryPageState()
      }
    }
    return historyByRoom.value[roomId]!
  }

  async function loadHistory(roomId: RoomId, opts?: { reset?: boolean }): Promise<void> {
    if (opts?.reset) {
      historyByRoom.value = {
        ...historyByRoom.value,
        [roomId]: createHistoryPageState()
      }
    }
    const page = ensureHistory(roomId)
    const started = beginHistoryRequest(page, page.cursor)
    if (!started) return
    historyByRoom.value = { ...historyByRoom.value, [roomId]: started }
    const token = started.requestToken
    const expectedGen = generation.value

    try {
      const result = await getPlatform().api.invoke('messages.history', {
        roomId,
        cursor: started.cursor,
        pageSize: 20
      })
      if (expectedGen !== generation.value) return
      if (historyByRoom.value[roomId]?.requestToken !== token) return

      const mapped = result.records.map(mapMessageDto).map(hydrateRichContent)
      dispatch({
        type: 'history-merge',
        roomId,
        messages: mapped,
        prepend: true
      })
      historyByRoom.value = {
        ...historyByRoom.value,
        [roomId]: completeHistoryRequest(
          historyByRoom.value[roomId]!,
          token,
          result.nextCursor,
          result.hasMore
        )
      }
    } catch (err) {
      if (expectedGen !== generation.value) return
      historyByRoom.value = {
        ...historyByRoom.value,
        [roomId]: failHistoryRequest(historyByRoom.value[roomId]!, token, {
          code: 'history_failed',
          message: toErrorMessage(err),
          retryable: true
        })
      }
    }
  }

  function applyRealtimeFinal(message: Message): void {
    const hydrated = hydrateRichContent(message)
    dispatch({ type: 'final', message: hydrated })
    // A recall (own or peer) invalidates the cached translation.
    if (hydrated.content.kind === 'recalled' && hydrated.serverId) {
      useMessageActionStore().clearTranslations(hydrated.serverId)
    }
  }

  function applyAck(clientMessageId: string, serverMsgId?: string, serverTs?: number): void {
    dispatch({ type: 'ack', clientMessageId, serverMsgId, serverTs })
  }

  function applyError(clientMessageId: string | undefined, message: string): void {
    if (!clientMessageId) return
    dispatch({
      type: 'error',
      clientMessageId,
      error: { code: 'server_reject', message, retryable: true }
    })
  }

  function applyAckTimeout(clientMessageId: string): void {
    dispatch({ type: 'ack-timeout', clientMessageId })
  }

  function enqueue(message: Message): void {
    dispatch({ type: 'enqueue', message })
  }

  function markSending(localKey: string): void {
    dispatch({ type: 'mark-sending', localKey })
  }

  function markRetry(localKey: string): void {
    dispatch({ type: 'retry', localKey })
  }

  const recallingIds = new Set<string>()

  function recall(serverId: string, placeholder?: string, reeditText?: string): void {
    dispatch({ type: 'recall', serverId, placeholder, reeditText })
  }

  function findByServerId(serverId: string): Message | undefined {
    const localKey = indexes.value.byServerId[serverId]
    return localKey ? indexes.value.byLocalKey[localKey] : undefined
  }

  /** Personal delete (DELETE /rooms/{roomId}/messages/{messageId}). */
  function deleteLocal(localKey: string): void {
    dispatch({ type: 'delete', localKey })
  }

  function deleteByServerId(serverId: string): void {
    dispatch({ type: 'delete', serverId })
  }

  /** Server MessageView after a recall, when the API echoes it back. */
  function applyRecalledMessage(message: Message): void {
    dispatch({ type: 'final', message: { ...message, state: 'sent' } })
  }

  async function recallRemote(
    roomId: RoomId,
    messageId: string,
    opts?: { placeholder?: string; reeditText?: string }
  ): Promise<void> {
    const existing = findByServerId(messageId)
    if (existing?.content.kind === 'recalled') return
    if (recallingIds.has(messageId)) return

    recallingIds.add(messageId)
    try {
      await getPlatform().api.invoke('messages.recall', { roomId, messageId })
      recall(messageId, opts?.placeholder, opts?.reeditText)
    } finally {
      recallingIds.delete(messageId)
    }
  }

  function isRecalling(messageId: string): boolean {
    return recallingIds.has(messageId)
  }

  function maxMessageSeq(roomId: RoomId): string | undefined {
    let best: string | undefined
    for (const msg of roomMessages(roomId)) {
      if (!msg.messageSeq) continue
      if (!best) {
        best = msg.messageSeq
        continue
      }
      try {
        if (BigInt(msg.messageSeq) > BigInt(best)) best = msg.messageSeq
      } catch {
        if (msg.messageSeq > best) best = msg.messageSeq
      }
    }
    return best
  }

  function clearRoom(roomId: RoomId): void {
    dispatch({ type: 'clear-room', roomId })
    clearRichContentForRoom(roomId)
    const { [roomId]: _, ...rest } = historyByRoom.value
    historyByRoom.value = rest
  }

  function reset(): void {
    generation.value += 1
    indexes.value = createEmptyMessageIndexes()
    historyByRoom.value = {}
  }

  function getMessage(localKey: string): Message | undefined {
    return indexes.value.byLocalKey[localKey]
  }

  return {
    indexes,
    historyByRoom,
    roomMessages,
    activeMessages,
    dispatch,
    loadHistory,
    applyRealtimeFinal,
    applyAck,
    applyError,
    applyAckTimeout,
    enqueue,
    markSending,
    markRetry,
    recall,
    recallRemote,
    deleteLocal,
    deleteByServerId,
    applyRecalledMessage,
    findByServerId,
    isRecalling,
    maxMessageSeq,
    clearRoom,
    reset,
    getMessage,
    ensureHistory
  }
})
