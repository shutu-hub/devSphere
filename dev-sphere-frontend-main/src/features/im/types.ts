import type {
  ClientMessageId,
  MessageId,
  RoomId,
  UserId
} from '../../../shared/contracts'
import type { DecodedMessageContent } from '../../../shared/codec'

export type { ClientMessageId, MessageId, RoomId, UserId }
export type MessageContent = DecodedMessageContent

export type MessageState =
  | 'queued'
  | 'sending'
  | 'accepted'
  | 'sent'
  | 'failed'
  | 'unknown'

export interface MessageError {
  code: string
  message: string
  retryable: boolean
}

/** Quoted-message preview; snippet is empty once the source was recalled/deleted. */
export interface ReplyPreview {
  messageId: MessageId
  fromUserId?: UserId | null
  kind?: string | null
  snippet: string
  recalled: boolean
  deleted: boolean
}

export interface Message {
  localKey: string
  clientMessageId?: ClientMessageId
  serverId?: MessageId
  roomId: RoomId
  senderId: UserId
  senderName?: string
  senderAvatar?: string
  content: MessageContent
  state: MessageState
  createdAt: number
  serverTime?: number
  error?: MessageError
  /** im/v1 messageSeq for rooms.read */
  messageSeq?: string
  /** Quoted message (im/v1 replyToMessageId + replyPreview). */
  replyToMessageId?: MessageId
  replyPreview?: ReplyPreview
}

export interface Conversation {
  id: RoomId
  type: number
  name: string
  avatar: string
  peerUserId?: UserId
  lastContent: string
  activeTime: number
  unreadNum: number
  memberCount?: number
  pinned?: boolean
  muted?: boolean
  draft?: string
  latestMessageSeq?: string
  readSeq?: string
}

export interface HistoryPageState {
  cursor: string | null
  hasMore: boolean
  loading: boolean
  error: MessageError | null
  requestToken: number
}

export interface OutboxItem {
  localKey: string
  clientMessageId: ClientMessageId
  roomId: RoomId
  targetId: string
  roomType: 1 | 2
  content: MessageContent
  createdAt: number
  state: MessageState
  attempts: number
  lastError?: MessageError
}

export interface Draft {
  roomId: RoomId
  text: string
  updatedAt: number
}

/** Coarse content bucket used by the history-search category tabs. */
export type SearchResultCategory = 'text' | 'code' | 'image' | 'file' | 'other'

export interface SearchResult {
  roomId: RoomId
  messageId: MessageId
  senderId: UserId
  senderName: string
  senderAvatar?: string
  summary: string
  createdAt: number
  category: SearchResultCategory
  /** Preview thumbnail for image hits. */
  thumbnailUrl?: string
  /** Precise jump is unavailable without a context API. */
  locateLimited: true
}

export interface MessageIndexes {
  byLocalKey: Record<string, Message>
  byServerId: Record<string, string>
  byClientId: Record<string, string>
  roomOrder: Record<string, string[]>
}

export type MessageAction =
  | { type: 'enqueue'; message: Message }
  | { type: 'mark-sending'; localKey: string }
  | {
      type: 'ack'
      clientMessageId: ClientMessageId
      serverMsgId?: MessageId
      serverTs?: number
    }
  | { type: 'final'; message: Message }
  | {
      type: 'error'
      clientMessageId?: ClientMessageId
      localKey?: string
      error: MessageError
    }
  | { type: 'ack-timeout'; clientMessageId: ClientMessageId }
  | { type: 'retry'; localKey: string }
  | {
      type: 'recall'
      serverId: MessageId
      placeholder?: string
      reeditText?: string
    }
  | { type: 'delete'; localKey?: string; serverId?: MessageId }
  | {
      type: 'history-merge'
      roomId: RoomId
      messages: Message[]
      prepend: boolean
    }
  | { type: 'clear-room'; roomId: RoomId }
  | { type: 'reset' }
