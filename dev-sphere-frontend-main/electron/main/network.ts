import { randomUUID } from 'node:crypto'
import { BrowserWindow } from 'electron'
import { parseJsonProtectingIds, tryIdString } from '../../shared/codec'
import {
  createAppError,
  type ApiEnvelope,
  type ApiInputMap,
  type ApiOperation,
  type ApiOutputMap,
  type ConversationDto,
  type MessageDto,
  type SendChatInput
} from '../../shared/contracts'
import { getOperationDefinition } from '../../shared/operations'
import { WsOuterType, type RealtimeEvent } from '../../shared/protocol'
import { IPC_CHANNELS } from '../../shared/contracts'
import { logger } from './logger'
import { mainRealtime } from './realtimeClient'
import {
  getAccessToken,
  getDesktopSessionMeta,
  invalidateSessionForAuthFailure
} from './session'
import { loadRuntimeConfig } from './storage'
import { getMainWindowSafe } from './window'

let eventUnsub: (() => void) | null = null
let pushTarget: BrowserWindow | null = null

export function setRealtimePushTarget(win: BrowserWindow | null): void {
  pushTarget = win
}

function joinBase(base: string, path: string): string {
  const b = base.replace(/\/$/, '')
  if (!path) return b
  const p = path.startsWith('/') ? path : `/${path}`
  return `${b}${p}`
}

function fillPath(template: string, input: Record<string, unknown>): string {
  return template.replace(/\{(\w+)\}/g, (_, key: string) => {
    const value = input[key]
    if (value == null || value === '') {
      throw createAppError('invalid_input', `Missing path param ${key}`)
    }
    return encodeURIComponent(String(value))
  })
}

function resolveUrl(
  operation: ApiOperation,
  input: Record<string, unknown>
): URL {
  const def = getOperationDefinition(operation)
  const config = loadRuntimeConfig()
  const path = fillPath(def.path, input)
  let base: string
  switch (def.family) {
    case 'im':
      base = config.imBaseUrl
      break
    case 'auth':
      base = config.authUserBaseUrl
      break
    default:
      base = config.httpBaseUrl
  }
  return new URL(joinBase(base, path))
}

export async function invokeApi<K extends ApiOperation>(
  operation: K,
  input: ApiInputMap[K]
): Promise<ApiOutputMap[K]> {
  const def = getOperationDefinition(operation)
  const token = getAccessToken()
  if (!token) {
    throw createAppError('unauthorized', 'Not authenticated', {
      operation,
      status: 401,
      retryable: false
    })
  }

  const inputRecord = (input ?? {}) as Record<string, unknown>
  const url = resolveUrl(operation, inputRecord)
  const init: RequestInit = {
    method: def.method,
    headers: {
      Authorization: `Bearer ${token}`,
      Accept: 'application/json',
      'X-Request-Id': randomUUID()
    }
  }

  const bodyOpsNeedJson =
    def.method === 'POST' || def.method === 'PUT' || def.method === 'PATCH'

  if (def.method === 'GET' || operation === 'groups.quit') {
    appendQuery(url, queryFor(operation, inputRecord))
  } else if (operation === 'contacts.delete' && def.method === 'DELETE') {
    init.headers = {
      ...init.headers,
      'Content-Type': 'application/json'
    }
    init.body = JSON.stringify(normalizeBody(operation, input))
  } else if (def.method === 'DELETE' && operation === 'rooms.delete') {
    appendQuery(url, inputRecord)
  } else if (def.method === 'DELETE') {
    // Path-only deletes (messages.delete / favorites.remove / reminders.cancel).
  } else if (bodyOpsNeedJson) {
    init.headers = {
      ...init.headers,
      'Content-Type': 'application/json'
    }
    init.body = JSON.stringify(normalizeBody(operation, input))
  }

  const response = await fetch(url, init)
  const text = await response.text()
  let parsed: unknown = null
  if (text) {
    try {
      parsed = parseJsonProtectingIds(text)
    } catch {
      throw createAppError('protocol_error', 'Invalid JSON response', {
        operation,
        status: response.status
      })
    }
  }

  // Structured business errors win over the status code: a 403 may be a
  // domain error (e.g. CALL_ACCESS_DENIED) that must not drop the session.
  const newError = asNewBusinessError(parsed)
  if (newError) {
    if (isSessionAuthCode(newError.code)) {
      stopRealtime()
      invalidateSessionForAuthFailure(newError.message)
    }
    throw createAppError(newError.code, newError.message, {
      operation,
      status: response.status,
      retryable: newError.retryable,
      traceId: newError.requestId
    })
  }

  if (response.status === 401 || response.status === 403) {
    stopRealtime()
    invalidateSessionForAuthFailure()
    throw createAppError('unauthorized', '登录已失效，请重新登录', {
      operation,
      status: response.status,
      retryable: false
    })
  }

  if (!response.ok && response.status !== 204) {
    throw createAppError('http_error', `HTTP ${response.status}`, {
      operation,
      status: response.status,
      retryable: response.status >= 500
    })
  }

  if (response.status === 204 || parsed == null || parsed === '') {
    return mapOutput(operation, null) as ApiOutputMap[K]
  }

  if (def.envelope === 'result' || looksLikeLegacyResult(parsed)) {
    const envelope = parsed as ApiEnvelope<unknown>
    const code = envelope.code as number | string
    const ok = code === 0 || code === 200 || code === '0' || code === '200'
    if (!ok) {
      if (code === 401 || code === '401' || code === 403 || code === '403') {
        stopRealtime()
        invalidateSessionForAuthFailure(envelope.msg || '登录已失效，请重新登录')
      }
      throw createAppError('business_error', envelope.msg || 'Business error', {
        operation,
        status: typeof code === 'number' ? code : undefined,
        traceId: envelope.traceId,
        retryable: false
      })
    }
    return mapOutput(operation, envelope.data) as ApiOutputMap[K]
  }

  return mapOutput(operation, parsed) as ApiOutputMap[K]
}

export function startRealtime(): void {
  const token = getAccessToken()
  const config = loadRuntimeConfig()
  const meta = getDesktopSessionMeta()
  if (!token) {
    throw createAppError('unauthorized', 'Not authenticated', { operation: 'realtime.start' })
  }
  if (!eventUnsub) {
    eventUnsub = mainRealtime.onEvent((event) => {
      if (event.kind === 'error' && isSessionAuthCode(event.payload.code)) {
        stopRealtime()
        invalidateSessionForAuthFailure(event.payload.message)
      }
      forwardRealtime(event)
    })
  }
  mainRealtime.start(config.wsBaseUrl, token, {
    sessionId: meta.sessionId,
    deviceId: meta.deviceId
  })
}

function isSessionAuthCode(code: string): boolean {
  return (
    code === 'AUTH_REQUIRED' ||
    code === 'SESSION_EXPIRED' ||
    code === 'SESSION_REVOKED' ||
    code === 'unauthorized'
  )
}

export function stopRealtime(): void {
  mainRealtime.stop()
}

export function sendChat(input: SendChatInput): void {
  const result = mainRealtime.sendChat(input)
  if (!result.ok) {
    throw createAppError('not_connected', result.error, {
      operation: 'realtime.sendChat',
      retryable: true
    })
  }
}

export function sendRtc(input: { targetId: string; data: string }): void {
  // Call signaling deliberately stays on the LEGACY WS frame:
  //   { type: 10, userId: <target uid>, data: "<signal json>" }
  // The server only routes RTC_SIGNAL from the legacy branch
  // (WebSocketServerHandler#channelRead0); v2 frames go to the IM v2 dispatcher
  // which has no RTC handler, so a v2 frame is silently dropped and the callee
  // never sees the offer. userId stays a string to avoid precision loss.
  const result = mainRealtime.send({
    type: WsOuterType.RTC_SIGNAL,
    userId: input.targetId,
    data: input.data
  })
  if (!result.ok) {
    throw createAppError('not_connected', result.error, {
      operation: 'realtime.sendRtc',
      retryable: true
    })
  }
}

function forwardRealtime(event: RealtimeEvent): void {
  const win = pushTarget ?? getMainWindowSafe()
  if (!win || win.isDestroyed()) return
  win.webContents.send(IPC_CHANNELS.realtimeEvent, event)
}

function appendQuery(url: URL, input: Record<string, unknown>): void {
  for (const [key, value] of Object.entries(input)) {
    if (value == null || value === '') continue
    if (typeof value === 'object') continue
    // Path placeholders are already consumed; skip residual path-only keys on IM GETs.
    if (key === 'messageId' || key === 'noticeId' || key === 'callId') continue
    url.searchParams.set(key, String(value))
  }
}

function queryFor(operation: ApiOperation, input: Record<string, unknown>): Record<string, unknown> {
  if (operation === 'rooms.list') {
    return {
      cursor: input.cursor,
      limit: input.limit ?? 50,
      filter: input.filter
    }
  }
  if (operation === 'messages.history') {
    return {
      cursor: input.cursor,
      limit: input.pageSize ?? input.limit ?? 20
    }
  }
  if (operation === 'messages.search') {
    return {
      q: input.keyword,
      cursor: input.cursor
    }
  }
  if (operation === 'favorites.list' || operation === 'reminders.list') {
    return {
      cursor: input.cursor,
      limit: input.limit ?? 20,
      status: operation === 'reminders.list' ? (input as { status?: string }).status : undefined
    }
  }
  if (operation === 'notifications.read') {
    return { id: input.noticeId }
  }
  if (operation === 'groups.quit') {
    return { roomId: input.roomId }
  }
  if (operation === 'users.profile') {
    // auth `user/getById` expects the numeric id as `id`.
    return { id: input.userId }
  }
  return input
}

function normalizeBody(operation: ApiOperation, input: unknown): unknown {
  if (operation === 'rooms.hide') {
    const value = input as ApiInputMap['rooms.hide']
    return {
      hidden: true,
      clientMutationId: value.clientMutationId ?? randomUUID()
    }
  }
  if (operation === 'rooms.read') {
    const value = input as ApiInputMap['rooms.read']
    return { messageSeq: value.messageSeq }
  }
  if (operation === 'messages.send') {
    return input
  }
  if (operation === 'messages.clear') {
    const value = input as ApiInputMap['messages.clear']
    return { clientMutationId: value.clientMutationId ?? randomUUID() }
  }
  if (operation === 'messages.recall') {
    const value = input as ApiInputMap['messages.recall']
    return { clientMutationId: value.clientMutationId ?? randomUUID() }
  }
  if (operation === 'messages.batchDelete') {
    const value = input as ApiInputMap['messages.batchDelete']
    return {
      messageIds: value.messageIds.map((id) => String(id)),
      clientMutationId: value.clientMutationId ?? randomUUID()
    }
  }
  if (operation === 'messages.forward') {
    const value = input as ApiInputMap['messages.forward']
    return {
      messageIds: value.messageIds.map((id) => String(id)),
      targetRoomIds: value.targetRoomIds.map((id) => String(id)),
      ...(value.note ? { note: value.note } : {}),
      clientMutationId: value.clientMutationId ?? randomUUID()
    }
  }
  if (operation === 'messages.translate') {
    const value = input as ApiInputMap['messages.translate']
    return {
      targetLanguage: value.targetLanguage,
      clientRequestId: value.clientRequestId ?? randomUUID()
    }
  }
  if (operation === 'favorites.create') {
    const value = input as ApiInputMap['favorites.create']
    return {
      roomId: String(value.roomId),
      messageId: String(value.messageId),
      clientMutationId: value.clientMutationId ?? randomUUID()
    }
  }
  if (operation === 'reminders.create') {
    const value = input as ApiInputMap['reminders.create']
    return {
      roomId: String(value.roomId),
      messageId: String(value.messageId),
      remindAt: value.remindAt,
      clientMutationId: value.clientMutationId ?? randomUUID()
    }
  }
  if (operation === 'contacts.applyFriend') {
    const value = input as ApiInputMap['contacts.applyFriend']
    return { userId: value.userId, remark: value.remark ?? '' }
  }
  if (operation === 'contacts.list') {
    return {}
  }
  if (operation === 'contacts.searchAddable') {
    const value = input as ApiInputMap['contacts.searchAddable']
    return { query: value.query }
  }
  if (operation === 'notifications.handle') {
    const value = input as ApiInputMap['notifications.handle']
    return {
      id: value.noticeId,
      noticeType: 3,
      processResult: value.result
    }
  }
  if (operation === 'session.updateProfile') {
    const value = input as ApiInputMap['session.updateProfile']
    return {
      userName: value.displayName,
      userAvatar: value.avatarUrl
    }
  }
  if (operation === 'rooms.delete') {
    return input
  }
  // Path-only callId must not leak into call bodies (backend validates them).
  if (operation === 'calls.create') {
    const value = input as ApiInputMap['calls.create']
    return {
      scope: value.scope,
      calleeUserId: value.calleeUserId,
      groupId: value.groupId,
      callType: value.callType,
      clientMutationId: value.clientMutationId ?? randomUUID()
    }
  }
  if (operation === 'calls.accept' || operation === 'calls.hangup') {
    return {}
  }
  if (operation === 'calls.reject') {
    const value = input as ApiInputMap['calls.reject']
    return { reason: value.reason ?? 'REJECTED' }
  }
  // Strip path-only keys from JSON bodies when residual fields remain
  if (input && typeof input === 'object') {
    const copy = { ...(input as Record<string, unknown>) }
    if (operation === 'groups.quit') return {}
    return copy
  }
  return input
}

function looksLikeLegacyResult(parsed: unknown): boolean {
  if (!parsed || typeof parsed !== 'object') return false
  const obj = parsed as Record<string, unknown>
  if (!('code' in obj)) return false
  const code = obj.code
  if (typeof code === 'string' && !/^\d+$/.test(code)) return false
  return 'msg' in obj || 'data' in obj
}

function asNewBusinessError(
  parsed: unknown
): { code: string; message: string; retryable: boolean; requestId?: string } | null {
  if (!parsed || typeof parsed !== 'object') return null
  const obj = parsed as Record<string, unknown>
  if (typeof obj.code !== 'string' || /^\d+$/.test(obj.code)) return null
  if (typeof obj.message !== 'string') return null
  // Success business objects never look like this; CursorPage / views have no message+string code.
  if ('items' in obj || 'roomId' in obj || 'messageId' in obj || 'records' in obj) return null
  return {
    code: obj.code,
    message: obj.message,
    retryable: Boolean(obj.retryable),
    requestId: obj.requestId != null ? String(obj.requestId) : undefined
  }
}

/** Normalise an id array from a response (string ids only, never numbers). */
function idList(value: unknown): string[] {
  if (!Array.isArray(value)) return []
  return value
    .map((item) => tryIdString(item))
    .filter((item): item is string => Boolean(item))
}

function mapOutput(operation: ApiOperation, data: unknown): unknown {
  if (operation === 'rooms.list') {
    const page = data as {
      items?: unknown[]
      records?: unknown[]
      nextCursor?: string | null
      hasMore?: boolean
      total?: number
      size?: number
      current?: number
      pages?: number
    } | null
    const rawItems = page?.items ?? page?.records ?? []
    const records = rawItems.map(mapConversation)
    return {
      records,
      total: page?.total ?? records.length,
      size: page?.size ?? records.length,
      current: page?.current ?? 1,
      pages: page?.pages ?? 1,
      nextCursor: page?.nextCursor ?? null,
      hasMore: Boolean(page?.hasMore)
    }
  }
  if (operation === 'rooms.detail') return mapConversation(data)
  if (operation === 'messages.history') {
    const page = data as {
      items?: unknown[]
      records?: unknown[]
      nextCursor?: string | null
      hasMore?: boolean
    } | null
    const rawItems = page?.items ?? page?.records ?? []
    return {
      records: rawItems.map(mapMessage),
      nextCursor: page?.nextCursor ?? null,
      hasMore: Boolean(page?.hasMore)
    }
  }
  if (operation === 'messages.send') return mapMessage(data)
  if (operation === 'messages.search') {
    if (Array.isArray(data)) return data.map(mapMessage)
    const page = data as { items?: unknown[] } | null
    return (page?.items ?? []).map(mapMessage)
  }
  if (operation === 'contacts.searchAddable') {
    if (data == null) {
      throw createAppError('not_found', '未找到可添加的用户或群', {
        operation,
        retryable: false
      })
    }
    const obj = data as Record<string, unknown>
    const uid = tryIdString(obj.uid)
    if (!uid) {
      throw createAppError('not_found', '未找到可添加的用户或群', {
        operation,
        retryable: false
      })
    }
    return {
      roomId: tryIdString(obj.roomId),
      uid,
      avatar: String(obj.avatar ?? ''),
      name: String(obj.name ?? ''),
      friendTarget: Number(obj.friendTarget) || 0,
      type: Number(obj.type) || 2
    }
  }
  if (operation === 'contacts.applyFriend') {
    return { ok: true }
  }
  if (operation === 'groups.create') {
    const obj = data as { roomId?: unknown; id?: unknown }
    const roomId = tryIdString(obj.roomId ?? obj.id)
    if (!roomId) throw createAppError('protocol_error', 'Missing roomId in create group response')
    return { roomId }
  }
  if (operation === 'session.profile' || operation === 'session.updateProfile') {
    return mapSessionUser(data)
  }
  if (operation === 'users.profile') {
    return { user: mapUserProfile(data) }
  }
  if (operation === 'messages.delete') {
    const obj = (data ?? {}) as Record<string, unknown>
    const messageId = tryIdString(obj.messageId)
    if (!messageId) {
      throw createAppError('protocol_error', 'Invalid delete response', { operation })
    }
    return { messageId, deleted: obj.deleted !== false }
  }

  if (operation === 'messages.batchDelete') {
    const obj = (data ?? {}) as Record<string, unknown>
    return {
      deleted: idList(obj.deleted),
      missing: idList(obj.missing),
      denied: idList(obj.denied)
    }
  }

  if (operation === 'messages.forward') {
    const obj = (data ?? {}) as Record<string, unknown>
    const results = Array.isArray(obj.results) ? obj.results : []
    const skipped = Array.isArray(obj.skipped) ? obj.skipped : []
    return {
      results: results.map((raw) => {
        const item = (raw ?? {}) as Record<string, unknown>
        return {
          targetRoomId: tryIdString(item.targetRoomId) ?? '',
          messageIds: idList(item.messageIds),
          error: item.error != null ? String(item.error) : null
        }
      }),
      skipped: skipped.map((raw) => {
        const item = (raw ?? {}) as Record<string, unknown>
        return {
          messageId: tryIdString(item.messageId) ?? '',
          reason: String(item.reason ?? 'UNKNOWN')
        }
      })
    }
  }

  if (operation === 'messages.translate') {
    const obj = (data ?? {}) as Record<string, unknown>
    return {
      messageId: tryIdString(obj.messageId) ?? '',
      targetLanguage: String(obj.targetLanguage ?? ''),
      sourceLanguage: obj.sourceLanguage != null ? String(obj.sourceLanguage) : null,
      translatedText: String(obj.translatedText ?? ''),
      provider: obj.provider != null ? String(obj.provider) : null,
      cached: Boolean(obj.cached),
      messageVersion: obj.messageVersion != null ? String(obj.messageVersion) : null
    }
  }

  if (operation === 'favorites.create') {
    const obj = (data ?? {}) as Record<string, unknown>
    const message = (obj.message ?? null) as Record<string, unknown> | null
    return {
      messageId: tryIdString(obj.messageId) ?? '',
      roomId: tryIdString(obj.roomId) ?? '',
      createdAt: obj.createdAt != null ? String(obj.createdAt) : undefined,
      status: String(obj.status ?? 'OK') === 'EXPIRED' ? 'EXPIRED' : 'OK',
      message: message
        ? {
            kind: message.kind != null ? String(message.kind) : undefined,
            fromUserId: tryIdString(message.fromUserId) ?? undefined,
            snippet: String(message.snippet ?? ''),
            createdAt: message.createdAt != null ? String(message.createdAt) : undefined
          }
        : undefined
    }
  }

  if (operation === 'favorites.remove') {
    const obj = (data ?? {}) as Record<string, unknown>
    return {
      messageId: tryIdString(obj.messageId) ?? '',
      removed: obj.removed !== false
    }
  }

  if (operation === 'reminders.create') {
    const obj = (data ?? {}) as Record<string, unknown>
    return {
      reminderId: String(obj.reminderId ?? ''),
      roomId: tryIdString(obj.roomId) ?? '',
      messageId: tryIdString(obj.messageId) ?? '',
      remindAt: obj.remindAt != null ? String(obj.remindAt) : undefined,
      status: String(obj.status ?? 'PENDING') as 'PENDING' | 'FIRED' | 'CANCELLED',
      createdAt: obj.createdAt != null ? String(obj.createdAt) : undefined,
      firedAt: obj.firedAt != null ? String(obj.firedAt) : undefined
    }
  }

  if (operation === 'reminders.cancel') {
    const obj = (data ?? {}) as Record<string, unknown>
    return {
      reminderId: String(obj.reminderId ?? ''),
      cancelled: obj.cancelled !== false
    }
  }

  if (operation === 'favorites.list') {
    const page = (data ?? {}) as {
      items?: unknown[]
      nextCursor?: string | null
      hasMore?: boolean
      upperBound?: string | null
    }
    return {
      items: Array.isArray(page.items) ? page.items : [],
      nextCursor: page.nextCursor ?? null,
      hasMore: Boolean(page.hasMore),
      upperBound: page.upperBound ?? null
    }
  }

  if (operation === 'reminders.list') {
    const page = (data ?? {}) as {
      items?: unknown[]
      nextCursor?: string | null
      hasMore?: boolean
      upperBound?: string | null
    }
    return {
      items: Array.isArray(page.items) ? page.items : [],
      nextCursor: page.nextCursor ?? null,
      hasMore: Boolean(page.hasMore),
      upperBound: page.upperBound ?? null
    }
  }

  if (operation === 'messages.recall') {
    // Contract: returns the recalled MessageView; fall back to a bare ack.
    if (data && typeof data === 'object' && 'messageId' in (data as Record<string, unknown>)) {
      try {
        return { ok: true, message: mapMessage(data) }
      } catch {
        return { ok: true }
      }
    }
    return { ok: true }
  }

  if (
    operation === 'rooms.hide' ||
    operation === 'rooms.delete' ||
    operation === 'rooms.read' ||
    operation === 'messages.clear' ||
    operation === 'contacts.remark' ||
    operation === 'contacts.delete' ||
    operation === 'groups.update' ||
    operation === 'groups.invite' ||
    operation === 'groups.kick' ||
    operation === 'groups.quit' ||
    operation === 'notifications.read' ||
    operation === 'notifications.handle'
  ) {
    return { ok: true }
  }
  return data
}

function mapSessionUser(data: unknown): { user: { id: string; displayName: string; avatarUrl?: string } } {
  const obj = (data ?? {}) as Record<string, unknown>
  const nested = (obj.user ?? obj) as Record<string, unknown>
  const id =
    tryIdString(nested.id) ??
    tryIdString(nested.userId) ??
    tryIdString(nested.uid) ??
    '0'
  return {
    user: {
      id,
      displayName: String(nested.displayName ?? nested.userName ?? nested.username ?? nested.name ?? ''),
      avatarUrl:
        nested.avatarUrl != null
          ? String(nested.avatarUrl)
          : nested.userAvatar != null
            ? String(nested.userAvatar)
            : nested.avatar != null
              ? String(nested.avatar)
              : undefined
    }
  }
}

/** Adapt auth `user/getById` (UserDetail) into UserProfileDto. */
function mapUserProfile(data: unknown): {
  id: string
  username: string
  displayName: string
  avatarUrl: string
  gender: number
} {
  const obj = (data ?? {}) as Record<string, unknown>
  const nested = (obj.user ?? obj) as Record<string, unknown>
  const id = tryIdString(nested.id) ?? tryIdString(nested.userId) ?? tryIdString(nested.uid)
  if (!id) {
    throw createAppError('not_found', '未找到该用户', {
      operation: 'users.profile',
      retryable: false
    })
  }
  const username = String(nested.username ?? '')
  const displayName = String(nested.realName ?? nested.displayName ?? nested.userName ?? username)
  return {
    id,
    username,
    displayName: displayName || username || id,
    avatarUrl: String(nested.headUrl ?? nested.avatarUrl ?? nested.avatar ?? ''),
    gender: Number(nested.gender) || 0
  }
}

/** Adapt ConversationView or legacy RoomVo into ConversationDto. */
function mapConversation(raw: unknown): ConversationDto {
  const obj = (raw ?? {}) as Record<string, unknown>
  const id = tryIdString(obj.id) ?? tryIdString(obj.roomId)
  if (!id) throw createAppError('protocol_error', 'Invalid room id')

  const roomType = obj.roomType
  let type = Number(obj.type) || 0
  if (!type) {
    type = roomType === 'GROUP' || roomType === 1 ? 1 : 2
  }

  const lastMessage = obj.lastMessage as Record<string, unknown> | null | undefined
  const lastBody = (lastMessage?.body ?? {}) as Record<string, unknown>
  const contentFromView =
    lastBody.text != null
      ? String(lastBody.text)
      : lastBody.code != null
        ? String(lastBody.code)
        : ''

  return {
    id,
    type,
    activeTime: String(obj.activeTime ?? lastMessage?.createdAt ?? ''),
    content: String(obj.content ?? contentFromView),
    roomName: String(obj.roomName ?? obj.name ?? ''),
    avatar: String(obj.avatar ?? ''),
    userId: tryIdString(obj.userId) ?? tryIdString(obj.peerUserId) ?? '0',
    unreadNum: Number(obj.unreadNum ?? obj.unreadCount) || 0,
    memberCount: obj.memberCount != null ? Number(obj.memberCount) : undefined,
    latestMessageSeq:
      obj.latestMessageSeq != null ? String(obj.latestMessageSeq) : undefined,
    readSeq: obj.readSeq != null ? String(obj.readSeq) : undefined
  }
}

/** Adapt MessageView or legacy chat DTO into MessageDto. */
function mapMessage(raw: unknown): MessageDto {
  const obj = (raw ?? {}) as Record<string, unknown>

  // Legacy shape already has fromUser/message
  if (obj.fromUser && obj.message) {
    const fromUser = obj.fromUser as Record<string, unknown>
    const message = obj.message as Record<string, unknown>
    const roomId = tryIdString(obj.roomId)
    const messageId = tryIdString(message.id)
    const uid = tryIdString(fromUser.uid)
    if (!roomId || !messageId || !uid) {
      throw createAppError('protocol_error', 'Invalid message dto')
    }
    return {
      fromUser: {
        uid,
        username: String(fromUser.username ?? ''),
        avatar: String(fromUser.avatar ?? '')
      },
      message: {
        id: messageId,
        sendTime: String(message.sendTime ?? ''),
        content: String(message.content ?? ''),
        type: Number(message.type) || 1
      },
      roomId,
      tempId: obj.tempId != null ? String(obj.tempId) : undefined,
      messageSeq: obj.messageSeq != null ? String(obj.messageSeq) : undefined,
      ...replyFields(obj)
    }
  }

  // MessageView
  const roomId = tryIdString(obj.roomId)
  const messageId = tryIdString(obj.messageId)
  const fromUserId = tryIdString(obj.fromUserId)
  if (!roomId || !messageId || !fromUserId) {
    throw createAppError('protocol_error', 'Invalid MessageView')
  }
  const status = String(obj.status ?? 'NORMAL')
  const kind = String(obj.kind ?? 'TEXT')
  const body = (obj.body ?? {}) as Record<string, unknown>
  const { wireType, content } = messageViewToWire(kind, status, body)

  return {
    fromUser: {
      uid: fromUserId,
      username: String(obj.fromUserName ?? ''),
      avatar: String(obj.fromUserAvatar ?? '')
    },
    message: {
      id: messageId,
      sendTime: String(obj.createdAt ?? ''),
      content,
      type: wireType
    },
    roomId,
    tempId: obj.clientMessageId != null ? String(obj.clientMessageId) : undefined,
    messageSeq: obj.messageSeq != null ? String(obj.messageSeq) : undefined,
    ...replyFields(obj)
  }
}

/** Map MessageView `replyToMessageId` + `replyPreview` (never render snippet when recalled/deleted). */
function replyFields(obj: Record<string, unknown>): {
  replyToMessageId?: string
  replyPreview?: {
    messageId: string
    fromUserId?: string | null
    kind?: string | null
    snippet: string
    recalled: boolean
    deleted: boolean
  }
} {
  const replyToMessageId = tryIdString(obj.replyToMessageId)
  const raw = obj.replyPreview
  if (!replyToMessageId && !raw) return {}
  if (!raw || typeof raw !== 'object') {
    return replyToMessageId ? { replyToMessageId } : {}
  }
  const preview = raw as Record<string, unknown>
  const messageId = tryIdString(preview.messageId) ?? replyToMessageId ?? ''
  const recalled = Boolean(preview.recalled)
  const deleted = Boolean(preview.deleted)
  return {
    replyToMessageId: replyToMessageId ?? messageId,
    replyPreview: {
      messageId,
      fromUserId: tryIdString(preview.fromUserId),
      kind: preview.kind != null ? String(preview.kind) : null,
      snippet: recalled || deleted ? '' : String(preview.snippet ?? ''),
      recalled,
      deleted
    }
  }
}

function messageViewToWire(
  kind: string,
  status: string,
  body: Record<string, unknown>
): { wireType: number; content: string } {
  if (status === 'RECALLED' || kind === 'RECALL_LEGACY') {
    return { wireType: 2, content: '消息已撤回' }
  }
  if (kind === 'IMAGE') {
    const att = firstAttachment(body)
    return {
      wireType: 3,
      content: JSON.stringify({
        v: 1,
        kind: 'image',
        url: att?.url ?? '',
        attachmentId: att?.attachmentId,
        name: att?.name,
        mime: att?.mimeType
      })
    }
  }
  if (kind === 'FILE') {
    const att = firstAttachment(body)
    return {
      wireType: 6,
      content: JSON.stringify({
        v: 1,
        kind: 'file',
        url: att?.url ?? '',
        attachmentId: att?.attachmentId,
        name: att?.name ?? 'file',
        size: Number(att?.sizeBytes) || 0,
        mime: att?.mimeType
      })
    }
  }
  if (kind === 'CODE') {
    const language = body.language != null ? String(body.language) : ''
    const code = body.code != null ? String(body.code) : ''
    return {
      wireType: 1,
      content: language ? `\`\`\`${language}\n${code}\n\`\`\`` : `\`\`\`\n${code}\n\`\`\``
    }
  }
  // Server-written call record cards: body.text holds `DURATION:MM:SS` / `CANCELLED` / ...
  // (docs/im/contracts/examples/message-kinds.json). Without this the card renders
  // as raw text because wireType falls through to TEXT.
  const callWireType = callRecordWireType(kind)
  if (callWireType) {
    return { wireType: callWireType, content: body.text != null ? String(body.text) : '' }
  }
  return { wireType: 1, content: body.text != null ? String(body.text) : '' }
}

/** MessageView `kind` → legacy wire type for call record / invite cards. */
export function callRecordWireType(kind: string): number | null {
  switch (kind) {
    case 'GROUP_CALL_INVITE':
      return 7
    case 'CALL_AUDIO':
    case 'VOICE_CALL':
      return 8
    case 'CALL_VIDEO':
    case 'VIDEO_CALL':
      return 9
    case 'VOICE_LEGACY':
      return 4
    case 'VIDEO_LEGACY':
      return 5
    default:
      return null
  }
}

function firstAttachment(body: Record<string, unknown>): {
  attachmentId?: string
  name?: string
  mimeType?: string
  sizeBytes?: number | string
  url?: string
} | null {
  const list = body.attachments
  if (!Array.isArray(list) || list.length === 0) return null
  return list[0] as {
    attachmentId?: string
    name?: string
    mimeType?: string
    sizeBytes?: number | string
    url?: string
  }
}

export function disposeNetwork(): void {
  stopRealtime()
  if (eventUnsub) {
    eventUnsub()
    eventUnsub = null
  }
  logger.info('network disposed')
}
