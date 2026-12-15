import { contentToWireType, encodeOutboundContent } from '../../../shared/codec'
import { toErrorMessage, type SendChatInput } from '../../../shared/contracts'
import { getPlatform } from '../../platform'
import { mapIncomingMessageRaw } from './mappers'
import type { Message, MessageContent, OutboxItem, ReplyPreview, RoomId } from './types'
import { Outbox } from './outbox'
import { DbOutboxStorage } from '../../db/repositories'
import { rememberRichContent } from './richContentCache'

export interface SendTextInput {
  roomId: RoomId
  targetId: string
  roomType: 1 | 2
  content: MessageContent
  selfId: string
  selfName?: string
  selfAvatar?: string
  /** Quoted message id for POST /im/v1/messages. */
  replyToMessageId?: string
  /** Optimistic quote block rendered before the server echoes replyPreview. */
  replyPreview?: ReplyPreview
}

export interface ChatClientDeps {
  outbox?: Outbox
  ackTimeoutMs?: number
}

function createLocalKey(): string {
  return `local_${crypto.randomUUID()}`
}

export class ChatClient {
  readonly outbox: Outbox
  private readonly ackTimeoutMs: number
  private ackTimers = new Map<string, ReturnType<typeof setTimeout>>()
  private serviceOrigin = 'default'

  constructor(deps: ChatClientDeps = {}) {
    this.outbox = deps.outbox ?? new Outbox(new DbOutboxStorage())
    this.ackTimeoutMs = deps.ackTimeoutMs ?? 15_000
  }

  async bindAccount(accountId: string, serviceOrigin: string): Promise<void> {
    this.serviceOrigin = serviceOrigin
    await this.outbox.open(accountId, serviceOrigin)
  }

  async clearAccount(): Promise<void> {
    this.clearAllAckTimers()
    await this.outbox.clearAccount()
  }

  createOutboundMessage(input: SendTextInput): Message {
    const clientMessageId = crypto.randomUUID()
    const localKey = createLocalKey()
    return {
      localKey,
      clientMessageId,
      roomId: input.roomId,
      senderId: input.selfId,
      senderName: input.selfName,
      senderAvatar: input.selfAvatar,
      content: input.content,
      state: 'queued',
      createdAt: Date.now(),
      replyToMessageId: input.replyToMessageId,
      replyPreview: input.replyPreview
    }
  }

  async enqueueAndSend(input: SendTextInput): Promise<Message> {
    const message = this.createOutboundMessage(input)
    const item: OutboxItem = {
      localKey: message.localKey,
      clientMessageId: message.clientMessageId!,
      roomId: message.roomId,
      targetId: input.targetId,
      roomType: input.roomType,
      content: message.content,
      createdAt: message.createdAt,
      state: 'queued',
      attempts: 0
    }
    await this.outbox.upsert(item)
    rememberRichContent({
      roomId: message.roomId,
      clientMessageId: message.clientMessageId,
      content: message.content
    })
    return message
  }

  /**
   * Returns a mapped server message when HTTP succeeds so callers can merge
   * into the message store before removing the outbox row.
   */
  async transmit(message: Message, targetId: string, roomType: 1 | 2): Promise<Message | null> {
    if (!message.clientMessageId) throw new Error('clientMessageId required')
    await this.outbox.updateState(message.localKey, 'sending')

    const sendBody = contentToSendBody(message.content)
    const platform = getPlatform()

    try {
      // Prefer HTTP /im/v1/messages (same idempotency key as WS MESSAGE_SEND).
      const dto = await platform.api.invoke('messages.send', {
        roomId: message.roomId,
        clientMessageId: message.clientMessageId,
        kind: sendBody.kind,
        body: sendBody.body,
        replyToMessageId: message.replyToMessageId
      })
      this.clearAckTimer(message.clientMessageId)
      await this.outbox.updateState(message.localKey, 'accepted')
      const mapped = mapIncomingMessageRaw(dto)
      // The current DTO does not echo attachments or the CODE kind; keep the
      // locally built content so the sender still sees images/files/code.
      const keepLocal =
        (message.content.kind === 'rich' || message.content.kind === 'code') &&
        mapped.content.kind !== message.content.kind
      const content = keepLocal ? message.content : mapped.content ?? message.content
      const serverId = mapped.serverId
      rememberRichContent({
        roomId: message.roomId,
        serverId,
        clientMessageId: message.clientMessageId,
        content
      })
      return {
        ...mapped,
        localKey: message.localKey,
        clientMessageId: message.clientMessageId ?? mapped.clientMessageId,
        roomId: message.roomId,
        senderId: mapped.senderId || message.senderId,
        senderName: mapped.senderName ?? message.senderName,
        senderAvatar: mapped.senderAvatar ?? message.senderAvatar,
        content,
        state: 'sent'
      }
    } catch (httpError) {
      // Fallback: WS v2 MESSAGE_SEND when HTTP path is unavailable.
      if (!platform.realtime) {
        await this.outbox.updateState(message.localKey, 'failed', {
          code: 'send_failed',
          message: toErrorMessage(httpError),
          retryable: true
        })
        throw httpError
      }
      const payload: SendChatInput = {
        roomId: message.roomId,
        targetId,
        roomType,
        content: encodeOutboundContent(message.content),
        tempId: message.clientMessageId,
        messageType: contentToWireType(message.content),
        kind: sendBody.kind,
        body: sendBody.body
      }
      try {
        await platform.realtime.sendChat(payload)
        this.armAckTimer(message.clientMessageId, message.localKey)
        return null
      } catch (error) {
        await this.outbox.updateState(message.localKey, 'failed', {
          code: 'send_failed',
          message: toErrorMessage(error),
          retryable: true
        })
        throw error
      }
    }
  }

  async retry(localKey: string): Promise<OutboxItem | null> {
    const item = this.outbox.get(localKey)
    if (!item) return null
    if (item.state === 'accepted' || item.state === 'sent') return null
    // Preserve the same clientMessageId
    await this.outbox.updateState(localKey, 'queued')
    return this.outbox.get(localKey) ?? null
  }

  onAck(clientMessageId: string): void {
    this.clearAckTimer(clientMessageId)
    const item = this.outbox.getByClientId(clientMessageId)
    if (!item) return
    void this.outbox.updateState(item.localKey, 'accepted')
  }

  onFinal(clientMessageId?: string): void {
    if (!clientMessageId) return
    this.clearAckTimer(clientMessageId)
    const item = this.outbox.getByClientId(clientMessageId)
    if (!item) return
    void this.outbox.remove(item.localKey)
  }

  onError(clientMessageId: string | undefined, message: string): void {
    if (!clientMessageId) return
    this.clearAckTimer(clientMessageId)
    const item = this.outbox.getByClientId(clientMessageId)
    if (!item) return
    void this.outbox.updateState(item.localKey, 'failed', {
      code: 'server_reject',
      message,
      retryable: true
    })
  }

  mapIncomingChat(raw: unknown): Message | null {
    try {
      return mapIncomingMessageRaw(raw)
    } catch {
      return null
    }
  }

  getServiceOrigin(): string {
    return this.serviceOrigin
  }

  private armAckTimer(clientMessageId: string, localKey: string): void {
    this.clearAckTimer(clientMessageId)
    const timer = setTimeout(() => {
      this.ackTimers.delete(clientMessageId)
      void this.outbox.updateState(localKey, 'unknown', {
        code: 'ack_timeout',
        message: '等待服务器确认超时',
        retryable: true
      })
    }, this.ackTimeoutMs)
    this.ackTimers.set(clientMessageId, timer)
  }

  private clearAckTimer(clientMessageId: string): void {
    const timer = this.ackTimers.get(clientMessageId)
    if (timer) clearTimeout(timer)
    this.ackTimers.delete(clientMessageId)
  }

  private clearAllAckTimers(): void {
    for (const timer of this.ackTimers.values()) clearTimeout(timer)
    this.ackTimers.clear()
  }
}

function contentToSendBody(content: MessageContent): {
  kind: 'TEXT' | 'CODE' | 'IMAGE' | 'FILE'
  body: {
    text?: string | null
    language?: string | null
    code?: string | null
    attachments?: Array<{
      attachmentId: string
      name?: string | null
      mimeType?: string | null
      sizeBytes?: number | string | null
      sha256?: string | null
    }> | null
  }
} {
  switch (content.kind) {
    case 'code':
      return {
        kind: 'CODE',
        body: { language: content.language ?? null, code: content.code }
      }
    case 'image':
      return {
        kind: 'IMAGE',
        body: {
          attachments: content.attachmentId
            ? [
                {
                  attachmentId: content.attachmentId,
                  name: content.name ?? null,
                  mimeType: content.mime ?? null
                }
              ]
            : null,
          text: content.url || null
        }
      }
    case 'file':
      return {
        kind: 'FILE',
        body: {
          attachments: content.attachmentId
            ? [
                {
                  attachmentId: content.attachmentId,
                  name: content.name,
                  mimeType: content.mime ?? null,
                  sizeBytes: content.size ?? null,
                  sha256: content.sha256 ?? null
                }
              ]
            : null,
          text: content.url || null
        }
      }
    case 'rich': {
      const attachments = content.attachments
        .filter((item) => Boolean(item.attachmentId))
        .map((item) => ({
          attachmentId: item.attachmentId!,
          name: item.name,
          mimeType: item.mime ?? null,
          sizeBytes: item.size ?? null,
          sha256: item.sha256 ?? null
        }))
      return {
        kind: 'TEXT',
        body: {
          text: content.text || null,
          attachments: attachments.length ? attachments : null
        }
      }
    }
    default:
      return {
        kind: 'TEXT',
        body: { text: content.kind === 'text' ? content.text : encodeOutboundContent(content) }
      }
  }
}

export const chatClient = new ChatClient()
