/** Wire protocol enums and payloads. No Electron/Vue runtime deps. */

export const WsOuterType = {
  LOGIN: 1,
  CHAT: 2,
  AUTHORIZE: 3,
  HEARTBEAT: 4,
  ERROR: 5,
  ACK: 6,
  RTC_SIGNAL: 10,
  AI_INTERVIEW: 11
} as const

export type WsOuterTypeCode = (typeof WsOuterType)[keyof typeof WsOuterType]

/**
 * Message type numbering must match the chat server:
 * 1 TEXT / 3 IMAGE / 6 FILE / 7 GROUP_CALL_INVITE / 8 VOICE_CALL / 9 VIDEO_CALL.
 * `VOICE` / `VIDEO` (4/5) are legacy media-message slots and are never written
 * for calls — the server owns the call record cards (type 8/9).
 */
export const MessageContentType = {
  TEXT: 1,
  RECALL: 2,
  IMAGE: 3,
  VOICE: 4,
  VIDEO: 5,
  FILE: 6,
  GROUP_CALL_INVITE: 7,
  VOICE_CALL: 8,
  VIDEO_CALL: 9
} as const

export type MessageContentTypeCode =
  (typeof MessageContentType)[keyof typeof MessageContentType]

/** Room type inside CHAT data payload. */
export const ChatRoomType = {
  GROUP: 1,
  PRIVATE: 2
} as const

export type ChatRoomTypeCode = (typeof ChatRoomType)[keyof typeof ChatRoomType]

export interface AckPayload {
  tempId: string
  serverMsgId?: string
  serverTs?: number
}

export interface ErrorPayload {
  tempId?: string
  code: string
  message: string
}

export interface WsEnvelope {
  type: number
  userId?: string
  data?: unknown
}

export interface ChatSendData {
  type: ChatRoomTypeCode
  content: string
  tempId: string
  messageType: MessageContentTypeCode
}

export interface FileMessagePayloadV1 {
  v: 1
  kind: 'file'
  url: string
  name: string
  size: number
  mime?: string
}

export interface ImageMessagePayloadV1 {
  v: 1
  kind: 'image'
  url: string
  width?: number
  height?: number
}

export type RealtimeEventKind =
  | 'connection'
  | 'chat'
  | 'ack'
  | 'error'
  | 'authorize'
  | 'heartbeat'
  | 'rtc'
  | 'unknown'

export interface RealtimeConnectionEvent {
  kind: 'connection'
  status: 'connecting' | 'connected' | 'offline' | 'error'
  generation: number
  reason?: string
}

export interface RealtimeChatEvent {
  kind: 'chat'
  generation: number
  raw: unknown
}

export interface RealtimeAckEvent {
  kind: 'ack'
  generation: number
  payload: AckPayload
}

export interface RealtimeErrorEvent {
  kind: 'error'
  generation: number
  payload: ErrorPayload
}

export interface RealtimeAuthorizeEvent {
  kind: 'authorize'
  generation: number
  raw: unknown
}

export interface RealtimeHeartbeatEvent {
  kind: 'heartbeat'
  generation: number
}

export interface RealtimeRtcEvent {
  kind: 'rtc'
  generation: number
  raw: unknown
}

export interface RealtimeUnknownEvent {
  kind: 'unknown'
  generation: number
  type: number | string
  raw: unknown
}

export type RealtimeEvent =
  | RealtimeConnectionEvent
  | RealtimeChatEvent
  | RealtimeAckEvent
  | RealtimeErrorEvent
  | RealtimeAuthorizeEvent
  | RealtimeHeartbeatEvent
  | RealtimeRtcEvent
  | RealtimeUnknownEvent

export function isKnownWsOuterType(type: number): type is WsOuterTypeCode {
  return (
    type === WsOuterType.LOGIN ||
    type === WsOuterType.CHAT ||
    type === WsOuterType.AUTHORIZE ||
    type === WsOuterType.HEARTBEAT ||
    type === WsOuterType.ERROR ||
    type === WsOuterType.ACK ||
    type === WsOuterType.RTC_SIGNAL ||
    type === WsOuterType.AI_INTERVIEW
  )
}
