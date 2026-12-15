import { ref } from 'vue'
import { RealtimeTransport } from '../features/im/realtimeTransport'
import { WsOuterType } from '../../shared/protocol'
import type { RealtimeEvent } from '../../shared/protocol'

/** @deprecated Prefer shared WsOuterType; kept for Web call sites. */
export const WSReqType = {
  LOGIN: WsOuterType.LOGIN,
  CHAT: WsOuterType.CHAT,
  AUTHORIZE: WsOuterType.AUTHORIZE,
  HEARTBEAT: WsOuterType.HEARTBEAT,
  ERROR: WsOuterType.ERROR,
  ACK: WsOuterType.ACK,
  RTC_SIGNAL: WsOuterType.RTC_SIGNAL
} as const

export type WSReqType = (typeof WSReqType)[keyof typeof WSReqType]

export interface WSBaseReq {
  type: WSReqType | number
  userId?: string
  data?: string
}

export const WSStatus = {
  CONNECTING: 0,
  OPEN: 1,
  CLOSING: 2,
  CLOSED: 3
} as const

export type WSStatusType = (typeof WSStatus)[keyof typeof WSStatus]

type ChatHandler = (data: unknown) => void
type AckHandler = (data: unknown) => void
type ErrorHandler = (data: unknown) => void
type RtcHandler = (data: unknown) => void

/**
 * Realtime facade used by the original Web app.
 * Does not import Pinia/Chat Store — consumers register handlers.
 */
class WebSocketService {
  private transport = new RealtimeTransport()
  private unsub: (() => void) | null = null
  private url = ''
  private token = ''
  public status = ref<WSStatusType>(WSStatus.CLOSED)

  private chatHandler: ChatHandler | null = null
  private ackHandler: AckHandler | null = null
  private errorHandler: ErrorHandler | null = null
  private rtcHandler: RtcHandler | null = null

  public registerChatHandler(handler: ChatHandler | null): void {
    this.chatHandler = handler
  }

  public registerAckHandler(handler: AckHandler | null): void {
    this.ackHandler = handler
  }

  public registerErrorHandler(handler: ErrorHandler | null): void {
    this.errorHandler = handler
  }

  public registerRtcHandler(handler: RtcHandler | null): void {
    this.rtcHandler = handler
  }

  connect(url: string, token: string): void {
    this.url = url
    this.token = token
    this.ensureSubscription()
    this.status.value = WSStatus.CONNECTING
    this.transport.start({ url, accessToken: token })
  }

  send(req: WSBaseReq): { ok: true } | { ok: false; error: string } {
    const result = this.transport.send(req)
    if (!result.ok) {
      console.warn('[WS] 发送失败，连接未就绪', result.error)
    }
    return result
  }

  ensureConnected(): void {
    if (this.status.value !== WSStatus.OPEN && this.url && this.token) {
      this.connect(this.url, this.token)
    }
  }

  close(): void {
    this.transport.stop()
    this.url = ''
    this.token = ''
    this.status.value = WSStatus.CLOSED
  }

  private ensureSubscription(): void {
    if (this.unsub) return
    this.unsub = this.transport.onEvent((event) => this.onEvent(event))
  }

  private onEvent(event: RealtimeEvent): void {
    switch (event.kind) {
      case 'connection':
        if (event.status === 'connecting') this.status.value = WSStatus.CONNECTING
        else if (event.status === 'connected') this.status.value = WSStatus.OPEN
        else this.status.value = WSStatus.CLOSED
        break
      case 'chat':
        this.chatHandler?.(event.raw)
        break
      case 'ack':
        this.ackHandler?.(event.payload)
        break
      case 'error':
        this.errorHandler?.(event.payload)
        break
      case 'rtc':
        this.rtcHandler?.(event.raw)
        break
      default:
        break
    }
  }
}

export default new WebSocketService()
