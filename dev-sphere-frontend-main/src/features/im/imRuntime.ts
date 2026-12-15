import { toErrorMessage } from '../../../shared/contracts'
import { accountDb } from '../../db'
import { getPlatform } from '../../platform'
import { useConversationStore } from '../../stores/conversationStore'
import { useMessageStore } from '../../stores/messageStore'
import { useMessageActionStore } from '../../stores/messageActionStore'
import { useContactStore } from '../../stores/contactStore'
import { useGroupStore } from '../../stores/groupStore'
import { useImNotificationStore } from '../../stores/imNotificationStore'
import { useSessionStore } from '../../stores/sessionStore'
import { useUiStore } from '../../stores/uiStore'
import webRTCService from '../../services/WebRTCService'
import { chatClient } from './chatClient'
import type { Message } from './types'

let stopRealtime: (() => void) | null = null
let boundGeneration = -1

export async function startImRuntime(): Promise<void> {
  const session = useSessionStore()
  const ui = useUiStore()
  const conversations = useConversationStore()
  const messages = useMessageStore()
  const platform = getPlatform()

  if (session.snapshot.status !== 'authenticated' || !session.snapshot.user) {
    return
  }

  const accountId = session.snapshot.user.id
  const origin = platform.kind
  accountDb.open({ env: 'desktop', serviceOrigin: origin, accountId })
  await chatClient.bindAccount(accountId, origin)

  await conversations.loadConversations()
  void useContactStore().loadContacts()
  void useImNotificationStore().fetchNotifications()

  if (stopRealtime) {
    stopRealtime()
    stopRealtime = null
  }

  if (!platform.realtime) {
    ui.setConnectionStatus(platform.kind === 'fixture' ? 'fixture' : 'unsupported')
    return
  }

  const unsub = platform.realtime.onEvent((event) => {
    if (event.kind === 'connection') {
      if (event.status === 'connected') {
        ui.setConnectionStatus(platform.kind === 'fixture' ? 'fixture' : 'connected')
        void conversations.refreshSnapshot()
        // Reconnect safety net: drop a local call the server already ended.
        void webRTCService.syncCallState()
      } else if (event.status === 'connecting') {
        ui.setConnectionStatus('connecting')
      } else if (event.status === 'error') {
        ui.setConnectionStatus('error')
      } else {
        ui.setConnectionStatus('offline')
      }
      return
    }

    if (event.kind === 'ack') {
      chatClient.onAck(event.payload.tempId)
      messages.applyAck(
        event.payload.tempId,
        event.payload.serverMsgId,
        event.payload.serverTs
      )
      return
    }

    if (event.kind === 'error') {
      chatClient.onError(event.payload.tempId, event.payload.message)
      messages.applyError(event.payload.tempId, event.payload.message)
      return
    }

    if (event.kind === 'chat') {
      const mapped = chatClient.mapIncomingChat(event.raw)
      if (!mapped) return
      chatClient.onFinal(mapped.clientMessageId)
      messages.applyRealtimeFinal(mapped)
      const selfId = session.snapshot.user?.id
      conversations.touchFromMessage(mapped, mapped.senderId === selfId)
    }
  })

  await platform.realtime.start()
  stopRealtime = () => {
    unsub()
    void platform.realtime?.stop()
  }
  boundGeneration = session.generation
}

export async function stopImRuntime(): Promise<void> {
  if (stopRealtime) {
    stopRealtime()
    stopRealtime = null
  }
  // Never leave a call overlay behind after logout / account switch.
  webRTCService.forceReset()
  await chatClient.clearAccount()
  accountDb.close()
  useConversationStore().reset()
  useMessageStore().reset()
  useMessageActionStore().reset()
  useContactStore().reset()
  useGroupStore().reset()
  useImNotificationStore().reset()
}

export async function sendOutbound(message: Message, targetId: string, roomType: 1 | 2): Promise<void> {
  const messages = useMessageStore()
  const conversations = useConversationStore()
  messages.enqueue(message)
  messages.markSending(message.localKey)
  conversations.touchFromMessage(message, true)
  try {
    const merged = await chatClient.transmit(message, targetId, roomType)
    if (merged) {
      // Merge HTTP send result into the timeline before dropping outbox.
      messages.applyRealtimeFinal(merged)
      chatClient.onFinal(message.clientMessageId)
    }
  } catch (error) {
    messages.dispatch({
      type: 'error',
      localKey: message.localKey,
      error: {
        code: 'send_failed',
        message: toErrorMessage(error),
        retryable: true
      }
    })
  }
}

export function getBoundGeneration(): number {
  return boundGeneration
}
