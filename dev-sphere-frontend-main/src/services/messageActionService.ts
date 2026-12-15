import {
  type ApiOutputMap,
  type BatchDeleteResultDto,
  type FavoritePageDto,
  type FavoriteViewDto,
  type ForwardResultDto,
  type MessageTranslationDto,
  type ReminderPageDto,
  type ReminderStatusCode,
  type ReminderViewDto,
  type RoomId
} from '../../shared/contracts'
import { getPlatform } from '../platform'

/**
 * Message-action API (see devSphere-im/docs/im/message-actions-frontend-prompt.md).
 *
 * `/im/v1/**` returns bare business objects (no `{ code, msg, data }` envelope), so
 * the legacy `utils/request.ts` axios instance must not be used. In this desktop
 * client every call goes through the platform bridge, which keeps the same
 * contract for Electron (main-process fetch), browser preview and Fixture.
 */
export class MessageActionError extends Error {
  readonly code: string
  readonly status?: number
  readonly retryable: boolean

  constructor(
    code: string,
    message: string,
    options: { status?: number; retryable?: boolean } = {}
  ) {
    super(message)
    this.name = 'MessageActionError'
    this.code = code
    this.status = options.status
    this.retryable = options.retryable ?? true
  }
}

function toActionError(error: unknown): MessageActionError {
  if (error instanceof MessageActionError) return error
  const source = (error ?? {}) as {
    code?: unknown
    message?: unknown
    status?: unknown
    retryable?: unknown
  }
  const code = typeof source.code === 'string' && source.code ? source.code : 'REQUEST_FAILED'
  const message =
    typeof source.message === 'string' && source.message.trim()
      ? source.message
      : error instanceof Error && error.message
        ? error.message
        : '操作失败，请稍后重试'
  return new MessageActionError(code, message, {
    status: typeof source.status === 'number' ? source.status : undefined,
    retryable: source.retryable !== false
  })
}

export function newClientMutationId(): string {
  const cryptoApi = globalThis.crypto
  if (cryptoApi && typeof cryptoApi.randomUUID === 'function') {
    return cryptoApi.randomUUID()
  }
  return `cm_${Date.now().toString(36)}_${Math.random().toString(36).slice(2, 10)}`
}

/** Human-readable copy for the documented error codes. */
export function describeMessageActionError(error: unknown): string {
  const code = error instanceof MessageActionError ? error.code : ''
  switch (code) {
    case 'MESSAGE_NOT_FOUND':
      return '消息已失效'
    case 'ROOM_ACCESS_DENIED':
      return '无权操作该会话'
    case 'VALIDATION_FAILED':
      return error instanceof Error && error.message ? error.message : '请求参数有误'
    case 'FAVORITE_LIMIT_EXCEEDED':
      return '收藏已达上限'
    case 'FAVORITE_NOT_FOUND':
      return '收藏已不存在'
    case 'TRANSLATION_DISABLED':
    case 'TRANSLATION_UNAVAILABLE':
      return '翻译暂不可用'
    case 'TRANSLATION_RATE_LIMITED':
      return '操作过于频繁，请稍后重试'
    case 'TRANSLATION_CONTENT_TOO_LONG':
      return '内容过长，暂不支持翻译'
    case 'REMINDER_TIME_INVALID':
      return '提醒时间无效'
    case 'REMINDER_NOT_FOUND':
      return '提醒已不存在'
    case 'REMINDER_LIMIT_EXCEEDED':
      return '提醒数量已达上限'
    case 'SERVICE_UNAVAILABLE':
      return '该功能暂未开放'
    case 'AUTH_REQUIRED':
    case 'unauthorized':
      return '登录已失效，请重新登录'
    default:
      return error instanceof Error && error.message ? error.message : '操作失败，请稍后重试'
  }
}

async function call<T>(run: () => Promise<T>): Promise<T> {
  try {
    return await run()
  } catch (error) {
    throw toActionError(error)
  }
}

const platform = () => getPlatform()

export const messageActionService = {
  /** DELETE /im/v1/rooms/{roomId}/messages/{messageId} — delete for me only. */
  deleteMessage(roomId: RoomId, messageId: string): Promise<ApiOutputMap['messages.delete']> {
    return call(() => platform().api.invoke('messages.delete', { roomId, messageId }))
  },

  /** POST /im/v1/rooms/{roomId}/messages/batch-delete — max 100 ids. */
  batchDelete(
    roomId: RoomId,
    messageIds: string[],
    clientMutationId?: string
  ): Promise<BatchDeleteResultDto> {
    return call(() =>
      platform().api.invoke('messages.batchDelete', {
        roomId,
        messageIds,
        clientMutationId: clientMutationId ?? newClientMutationId()
      })
    )
  },

  /** POST /im/v1/rooms/{sourceRoomId}/messages/forward — max 10 target rooms. */
  forward(
    sourceRoomId: RoomId,
    messageIds: string[],
    targetRoomIds: RoomId[],
    note?: string,
    clientMutationId?: string
  ): Promise<ForwardResultDto> {
    return call(() =>
      platform().api.invoke('messages.forward', {
        sourceRoomId,
        messageIds,
        targetRoomIds,
        note,
        clientMutationId: clientMutationId ?? newClientMutationId()
      })
    )
  },

  /** POST /im/v1/rooms/{roomId}/messages/{messageId}/translate */
  translate(
    roomId: RoomId,
    messageId: string,
    targetLanguage: string,
    clientRequestId?: string
  ): Promise<MessageTranslationDto> {
    return call(() =>
      platform().api.invoke('messages.translate', {
        roomId,
        messageId,
        targetLanguage,
        clientRequestId: clientRequestId ?? newClientMutationId()
      })
    )
  },

  /** POST /im/v1/favorites (idempotent by clientMutationId). */
  favorite(
    roomId: RoomId,
    messageId: string,
    clientMutationId?: string
  ): Promise<FavoriteViewDto> {
    return call(() =>
      platform().api.invoke('favorites.create', {
        roomId,
        messageId,
        clientMutationId: clientMutationId ?? newClientMutationId()
      })
    )
  },

  /** DELETE /im/v1/favorites/{messageId} — idempotent. */
  unfavorite(messageId: string): Promise<ApiOutputMap['favorites.remove']> {
    return call(() => platform().api.invoke('favorites.remove', { messageId }))
  },

  /** GET /im/v1/favorites?cursor=&limit= */
  listFavorites(cursor?: string | null, limit = 20): Promise<FavoritePageDto> {
    return call(() => platform().api.invoke('favorites.list', { cursor: cursor ?? null, limit }))
  },

  /** POST /im/v1/reminders */
  createReminder(
    roomId: RoomId,
    messageId: string,
    remindAtIso: string,
    clientMutationId?: string
  ): Promise<ReminderViewDto> {
    return call(() =>
      platform().api.invoke('reminders.create', {
        roomId,
        messageId,
        remindAt: remindAtIso,
        clientMutationId: clientMutationId ?? newClientMutationId()
      })
    )
  },

  /** DELETE /im/v1/reminders/{reminderId} */
  cancelReminder(reminderId: string): Promise<ApiOutputMap['reminders.cancel']> {
    return call(() => platform().api.invoke('reminders.cancel', { reminderId }))
  },

  /** GET /im/v1/reminders?status=&cursor=&limit= */
  listReminders(
    status?: ReminderStatusCode,
    cursor?: string | null,
    limit = 20
  ): Promise<ReminderPageDto> {
    return call(() =>
      platform().api.invoke('reminders.list', { status, cursor: cursor ?? null, limit })
    )
  }
}

export default messageActionService
