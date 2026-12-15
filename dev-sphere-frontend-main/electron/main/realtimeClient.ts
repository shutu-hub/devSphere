import { randomUUID } from 'node:crypto'
import {
  normalizeWsData,
  parseJsonProtectingIds
} from '../../shared/codec'
import type { SendChatInput } from '../../shared/contracts'
import {
  WsOuterType,
  type AckPayload,
  type ErrorPayload,
  type RealtimeEvent,
  type WsEnvelope
} from '../../shared/protocol'

type Listener = (event: RealtimeEvent) => void

type SessionMeta = {
  sessionId?: string | null
  deviceId?: string | null
}

/**
 * Main-process WebSocket client.
 * Prefers WS protocol v2 (string type + version:2); still accepts legacy numeric frames.
 */
export class MainRealtimeClient {
  private ws: WebSocket | null = null
  private generation = 0
  private manuallyStopped = false
  private listeners = new Set<Listener>()
  private heartbeatTimer: NodeJS.Timeout | null = null
  private watchdogTimer: NodeJS.Timeout | null = null
  private reconnectTimer: NodeJS.Timeout | null = null
  private backoffMs = 1000
  private lastRecvAt = 0
  private url = ''
  private token = ''
  private sessionMeta: SessionMeta = {}

  onEvent(listener: Listener): () => void {
    this.listeners.add(listener)
    return () => this.listeners.delete(listener)
  }

  start(url: string, accessToken: string, meta: SessionMeta = {}): void {
    this.url = url
    this.token = accessToken
    this.sessionMeta = meta
    this.manuallyStopped = false
    this.open()
  }

  stop(): void {
    this.manuallyStopped = true
    this.clearTimers()
    this.generation += 1
    this.ws?.close(1000, 'manual_stop')
    this.ws = null
    this.emit({
      kind: 'connection',
      status: 'offline',
      generation: this.generation,
      reason: 'manual_stop'
    })
  }

  send(raw: unknown): { ok: true } | { ok: false; error: string } {
    if (!this.ws || this.ws.readyState !== WebSocket.OPEN) {
      return { ok: false, error: 'not_connected' }
    }
    try {
      this.ws.send(typeof raw === 'string' ? raw : JSON.stringify(raw))
      return { ok: true }
    } catch (error) {
      return { ok: false, error: error instanceof Error ? error.message : String(error) }
    }
  }

  sendChat(input: SendChatInput): { ok: true } | { ok: false; error: string } {
    const kind = input.kind ?? wireTypeToKind(input.messageType)
    const body =
      input.body ??
      (kind === 'TEXT'
        ? { text: input.content }
        : kind === 'CODE'
          ? { code: input.content }
          : { text: input.content })

    return this.send({
      version: 2,
      requestId: randomUUID(),
      type: 'MESSAGE_SEND',
      data: {
        roomId: input.roomId,
        clientMessageId: input.tempId,
        kind,
        body
      }
    })
  }

  private open(): void {
    if (this.manuallyStopped) return
    this.clearReconnect()
    this.generation += 1
    const gen = this.generation
    this.emit({ kind: 'connection', status: 'connecting', generation: gen })

    const params = new URLSearchParams()
    params.set('accessToken', this.token)
    if (this.sessionMeta.sessionId) params.set('sessionId', this.sessionMeta.sessionId)
    if (this.sessionMeta.deviceId) params.set('deviceId', this.sessionMeta.deviceId)
    const sep = this.url.includes('?') ? '&' : '?'
    const wsUrl = `${this.url}${sep}${params.toString()}`

    try {
      this.ws = new WebSocket(wsUrl)
    } catch (error) {
      this.emit({
        kind: 'connection',
        status: 'error',
        generation: gen,
        reason: error instanceof Error ? error.message : String(error)
      })
      this.scheduleReconnect()
      return
    }

    const socket = this.ws
    socket.onopen = () => {
      if (gen !== this.generation) return
      this.backoffMs = 1000
      this.lastRecvAt = Date.now()
      this.emit({ kind: 'connection', status: 'connected', generation: gen })
      this.startHeartbeat(gen)
    }

    socket.onmessage = (event) => {
      if (gen !== this.generation) return
      this.lastRecvAt = Date.now()
      this.dispatch(gen, event.data)
    }

    socket.onerror = () => {
      if (gen !== this.generation) return
      this.emit({ kind: 'connection', status: 'error', generation: gen, reason: 'socket_error' })
    }

    socket.onclose = () => {
      if (gen !== this.generation) return
      this.stopHeartbeat()
      this.ws = null
      this.emit({ kind: 'connection', status: 'offline', generation: gen })
      if (!this.manuallyStopped) this.scheduleReconnect()
    }
  }

  private dispatch(generation: number, data: unknown): void {
    if (data === 'PONG' || data === 'pong') {
      this.emit({ kind: 'heartbeat', generation })
      return
    }
    let parsed: unknown
    try {
      parsed = typeof data === 'string' ? parseJsonProtectingIds(data) : data
    } catch {
      return
    }
    if (!parsed || typeof parsed !== 'object') return

    const obj = parsed as Record<string, unknown>
    // WS v2: version + string type
    if (obj.version === 2 || typeof obj.type === 'string') {
      this.dispatchV2(generation, obj)
      return
    }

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
      default:
        this.emit({ kind: 'unknown', generation, type, raw: payload })
    }
  }

  private dispatchV2(generation: number, obj: Record<string, unknown>): void {
    const type = String(obj.type ?? '')
    const data = obj.data

    switch (type) {
      case 'PONG':
        this.emit({ kind: 'heartbeat', generation })
        break
      case 'MESSAGE_CREATED':
        this.emit({ kind: 'chat', generation, raw: data })
        break
      case 'MESSAGE_ACK': {
        const ackObj = (data ?? {}) as Record<string, unknown>
        const clientMessageId =
          ackObj.clientMessageId != null ? String(ackObj.clientMessageId) : ''
        if (!clientMessageId) break
        this.emit({
          kind: 'ack',
          generation,
          payload: {
            tempId: clientMessageId,
            serverMsgId: ackObj.messageId != null ? String(ackObj.messageId) : undefined,
            serverTs: ackObj.createdAt ? Date.parse(String(ackObj.createdAt)) : undefined
          }
        })
        break
      }
      case 'ERROR': {
        const err =
          (obj.error as Record<string, unknown> | undefined) ??
          (data as Record<string, unknown> | undefined) ??
          {}
        this.emit({
          kind: 'error',
          generation,
          payload: {
            tempId:
              err.clientMessageId != null
                ? String(err.clientMessageId)
                : obj.requestId != null
                  ? String(obj.requestId)
                  : undefined,
            code: String(err.code ?? 'server_error'),
            message: String(err.message ?? err.msg ?? 'Server error')
          }
        })
        break
      }
      default:
        this.emit({ kind: 'unknown', generation, type, raw: data ?? obj })
    }
  }

  private startHeartbeat(generation: number): void {
    this.stopHeartbeat()
    // Doc suggests ~20s PING for v2 idle (server closes ~50s).
    this.heartbeatTimer = setInterval(() => {
      if (generation !== this.generation) return
      this.send({
        version: 2,
        requestId: randomUUID(),
        type: 'PING',
        data: {}
      })
    }, 20_000)
    this.watchdogTimer = setInterval(() => {
      if (generation !== this.generation) return
      if (Date.now() - this.lastRecvAt > 45_000) {
        this.emit({
          kind: 'connection',
          status: 'error',
          generation,
          reason: 'heartbeat_timeout'
        })
        this.ws?.close(4000, 'heartbeat_timeout')
      }
    }, 5_000)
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
    this.backoffMs = Math.min(this.backoffMs * 2, 30_000)
    this.reconnectTimer = setTimeout(() => {
      this.reconnectTimer = null
      if (!this.manuallyStopped) this.open()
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

  private emit(event: RealtimeEvent): void {
    for (const listener of this.listeners) {
      try {
        listener(event)
      } catch {
        // ignore listener errors
      }
    }
  }
}

function wireTypeToKind(messageType: number): 'TEXT' | 'CODE' | 'IMAGE' | 'FILE' {
  if (messageType === 3) return 'IMAGE'
  if (messageType === 6) return 'FILE'
  return 'TEXT'
}

function normalizeAck(payload: unknown): AckPayload | null {
  if (!payload || typeof payload !== 'object') return null
  const obj = payload as Record<string, unknown>
  if (typeof obj.tempId !== 'string' || !obj.tempId) return null
  return {
    tempId: obj.tempId,
    serverMsgId: obj.serverMsgId != null ? String(obj.serverMsgId) : undefined,
    serverTs: obj.serverTs != null ? Number(obj.serverTs) : undefined
  }
}

function normalizeError(payload: unknown): ErrorPayload | null {
  if (!payload || typeof payload !== 'object') {
    return { code: 'protocol_error', message: 'Malformed ERROR payload' }
  }
  const obj = payload as Record<string, unknown>
  return {
    tempId: obj.tempId != null ? String(obj.tempId) : undefined,
    code: String(obj.code ?? 'server_error'),
    message: String(obj.message ?? obj.msg ?? 'Server error')
  }
}

export const mainRealtime = new MainRealtimeClient()
