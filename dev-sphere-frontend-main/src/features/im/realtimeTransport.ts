import {
  normalizeWsData,
  parseJsonProtectingIds
} from '../../../shared/codec'
import {
  WsOuterType,
  type AckPayload,
  type ErrorPayload,
  type RealtimeEvent,
  type WsEnvelope
} from '../../../shared/protocol'

export type TransportStatus = 'idle' | 'connecting' | 'connected' | 'offline' | 'error'

export interface RealtimeTransportOptions {
  url: string
  accessToken: string
  heartbeatIntervalMs?: number
  heartbeatTimeoutMs?: number
  maxBackoffMs?: number
  /** Injected for tests */
  webSocketFactory?: (url: string) => WebSocket
  now?: () => number
}

type Listener = (event: RealtimeEvent) => void

/**
 * Pinia-free WebSocket transport: connect, heartbeat, backoff reconnect,
 * generation isolation, event fan-out. Does not import stores.
 */
export class RealtimeTransport {
  private ws: WebSocket | null = null
  private generation = 0
  private status: TransportStatus = 'idle'
  private manuallyStopped = false
  private listeners = new Set<Listener>()
  private heartbeatTimer: ReturnType<typeof setInterval> | null = null
  private watchdogTimer: ReturnType<typeof setInterval> | null = null
  private reconnectTimer: ReturnType<typeof setTimeout> | null = null
  private backoffMs = 1000
  private lastRecvAt = 0
  private options: RealtimeTransportOptions | null = null

  private readonly heartbeatIntervalMs: number
  private readonly heartbeatTimeoutMs: number
  private readonly maxBackoffMs: number
  private readonly webSocketFactory: (url: string) => WebSocket
  private readonly now: () => number

  constructor(defaults?: Partial<RealtimeTransportOptions>) {
    this.heartbeatIntervalMs = defaults?.heartbeatIntervalMs ?? 10_000
    this.heartbeatTimeoutMs = defaults?.heartbeatTimeoutMs ?? 30_000
    this.maxBackoffMs = defaults?.maxBackoffMs ?? 30_000
    this.webSocketFactory =
      defaults?.webSocketFactory ?? ((url: string) => new WebSocket(url))
    this.now = defaults?.now ?? (() => Date.now())
  }

  onEvent(listener: Listener): () => void {
    this.listeners.add(listener)
    return () => this.listeners.delete(listener)
  }

  getGeneration(): number {
    return this.generation
  }

  getStatus(): TransportStatus {
    return this.status
  }

  start(options: RealtimeTransportOptions): void {
    this.options = options
    this.manuallyStopped = false
    this.openSocket()
  }

  stop(): void {
    this.manuallyStopped = true
    this.clearTimers()
    this.generation += 1
    if (this.ws) {
      try {
        this.ws.close(1000, 'manual_stop')
      } catch {
        // ignore
      }
      this.ws = null
    }
    this.setStatus('offline', 'manual_stop')
  }

  send(raw: unknown): { ok: true } | { ok: false; error: string } {
    if (!this.ws || this.ws.readyState !== WebSocket.OPEN) {
      return { ok: false, error: 'not_connected' }
    }
    try {
      this.ws.send(typeof raw === 'string' ? raw : JSON.stringify(raw))
      return { ok: true }
    } catch (error) {
      return {
        ok: false,
        error: error instanceof Error ? error.message : String(error)
      }
    }
  }

  sendChat(input: {
    targetId: string
    roomType: 1 | 2
    content: string
    tempId: string
    messageType: number
  }): { ok: true } | { ok: false; error: string } {
    return this.send({
      type: WsOuterType.CHAT,
      userId: input.targetId,
      data: JSON.stringify({
        type: input.roomType,
        content: input.content,
        tempId: input.tempId,
        messageType: input.messageType
      })
    })
  }

  private openSocket(): void {
    if (!this.options || this.manuallyStopped) return
    this.clearReconnect()
    this.generation += 1
    const gen = this.generation
    this.setStatus('connecting')

    let wsUrl = this.options.url
    if (wsUrl.startsWith('/')) {
      const protocol = typeof location !== 'undefined' && location.protocol === 'https:' ? 'wss:' : 'ws:'
      const host = typeof location !== 'undefined' ? location.host : 'localhost'
      wsUrl = `${protocol}//${host}${wsUrl}`
    }
    const sep = wsUrl.includes('?') ? '&' : '?'
    wsUrl = `${wsUrl}${sep}accessToken=${encodeURIComponent(this.options.accessToken)}`

    try {
      const factory = this.options.webSocketFactory ?? this.webSocketFactory
      this.ws = factory(wsUrl)
    } catch (error) {
      this.setStatus('error', error instanceof Error ? error.message : String(error))
      this.scheduleReconnect()
      return
    }

    const socket = this.ws
    socket.onopen = () => {
      if (gen !== this.generation) return
      this.backoffMs = 1000
      this.lastRecvAt = this.now()
      this.setStatus('connected')
      this.startHeartbeat(gen)
    }

    socket.onmessage = (event) => {
      if (gen !== this.generation) return
      this.lastRecvAt = this.now()
      this.dispatchRaw(gen, event.data)
    }

    socket.onerror = () => {
      if (gen !== this.generation) return
      this.setStatus('error', 'socket_error')
    }

    socket.onclose = (ev) => {
      if (gen !== this.generation) return
      this.stopHeartbeat()
      this.ws = null
      this.setStatus('offline', ev.reason || `code_${ev.code}`)
      if (!this.manuallyStopped) this.scheduleReconnect()
    }
  }

  private dispatchRaw(generation: number, data: unknown): void {
    if (data === 'PONG' || data === 'pong') {
      this.emit({ kind: 'heartbeat', generation })
      return
    }

    let parsed: unknown
    try {
      parsed =
        typeof data === 'string' ? parseJsonProtectingIds(data) : data
    } catch {
      console.warn('[RealtimeTransport] protocol parse failed')
      return
    }

    if (!parsed || typeof parsed !== 'object') return
    const envelope = parsed as WsEnvelope
    const type = Number(envelope.type)
    const payload = normalizeWsData(envelope.data)

    switch (type) {
      case WsOuterType.CHAT:
        this.emit({ kind: 'chat', generation, raw: payload })
        break
      case WsOuterType.ACK: {
        const ack = normalizeAck(payload)
        if (ack) this.emit({ kind: 'ack', generation, payload: ack })
        break
      }
      case WsOuterType.ERROR: {
        const err = normalizeError(payload)
        if (err) this.emit({ kind: 'error', generation, payload: err })
        break
      }
      case WsOuterType.AUTHORIZE:
        this.emit({ kind: 'authorize', generation, raw: payload })
        break
      case WsOuterType.HEARTBEAT:
        this.emit({ kind: 'heartbeat', generation })
        break
      case WsOuterType.RTC_SIGNAL:
        this.emit({ kind: 'rtc', generation, raw: payload })
        break
      case WsOuterType.AI_INTERVIEW:
        this.emit({ kind: 'unknown', generation, type, raw: payload })
        break
      default:
        this.emit({ kind: 'unknown', generation, type, raw: payload })
        console.warn('[RealtimeTransport] ignoring unknown event type', type)
    }
  }

  private startHeartbeat(generation: number): void {
    this.stopHeartbeat()
    const interval =
      this.options?.heartbeatIntervalMs ?? this.heartbeatIntervalMs
    const timeout =
      this.options?.heartbeatTimeoutMs ?? this.heartbeatTimeoutMs

    this.heartbeatTimer = setInterval(() => {
      if (generation !== this.generation) return
      this.send({ type: WsOuterType.HEARTBEAT })
    }, interval)

    this.watchdogTimer = setInterval(() => {
      if (generation !== this.generation) return
      if (this.now() - this.lastRecvAt > timeout) {
        this.setStatus('error', 'heartbeat_timeout')
        try {
          this.ws?.close(4000, 'heartbeat_timeout')
        } catch {
          // ignore
        }
      }
    }, Math.min(5000, timeout / 2))
  }

  private stopHeartbeat(): void {
    if (this.heartbeatTimer) clearInterval(this.heartbeatTimer)
    if (this.watchdogTimer) clearInterval(this.watchdogTimer)
    this.heartbeatTimer = null
    this.watchdogTimer = null
  }

  private scheduleReconnect(): void {
    if (this.manuallyStopped || this.reconnectTimer) return
    const delay = this.backoffMs
    this.backoffMs = Math.min(this.backoffMs * 2, this.maxBackoffMs)
    this.reconnectTimer = setTimeout(() => {
      this.reconnectTimer = null
      if (!this.manuallyStopped) this.openSocket()
    }, delay)
  }

  private clearReconnect(): void {
    if (this.reconnectTimer) clearTimeout(this.reconnectTimer)
    this.reconnectTimer = null
  }

  private clearTimers(): void {
    this.stopHeartbeat()
    this.clearReconnect()
  }

  private setStatus(status: TransportStatus, reason?: string): void {
    this.status = status
    const mapped =
      status === 'connecting'
        ? 'connecting'
        : status === 'connected'
          ? 'connected'
          : status === 'error'
            ? 'error'
            : 'offline'
    this.emit({
      kind: 'connection',
      status: mapped,
      generation: this.generation,
      reason
    })
  }

  private emit(event: RealtimeEvent): void {
    for (const listener of this.listeners) {
      try {
        listener(event)
      } catch (error) {
        console.warn(
          '[RealtimeTransport] listener error',
          error instanceof Error ? error.message : String(error)
        )
      }
    }
  }
}

function normalizeAck(payload: unknown): AckPayload | null {
  if (!payload || typeof payload !== 'object') return null
  const obj = payload as Record<string, unknown>
  const tempId = obj.tempId
  if (typeof tempId !== 'string' || !tempId) return null
  return {
    tempId,
    serverMsgId:
      obj.serverMsgId != null ? String(obj.serverMsgId) : undefined,
    serverTs:
      typeof obj.serverTs === 'number'
        ? obj.serverTs
        : obj.serverTs != null
          ? Number(obj.serverTs)
          : undefined
  }
}

function normalizeError(payload: unknown): ErrorPayload | null {
  if (!payload || typeof payload !== 'object') {
    return {
      code: 'protocol_error',
      message: 'Malformed ERROR payload'
    }
  }
  const obj = payload as Record<string, unknown>
  return {
    tempId: obj.tempId != null ? String(obj.tempId) : undefined,
    code: String(obj.code ?? 'server_error'),
    message: String(obj.message ?? obj.msg ?? 'Server error')
  }
}

export const realtimeTransport = new RealtimeTransport()
