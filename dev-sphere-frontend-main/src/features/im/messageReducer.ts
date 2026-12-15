import type {
  Message,
  MessageAction,
  MessageIndexes,
  MessageState
} from './types'

const TERMINAL_SENT: MessageState = 'sent'

function cloneIndexes(state: MessageIndexes): MessageIndexes {
  return {
    byLocalKey: { ...state.byLocalKey },
    byServerId: { ...state.byServerId },
    byClientId: { ...state.byClientId },
    roomOrder: Object.fromEntries(
      Object.entries(state.roomOrder).map(([roomId, keys]) => [roomId, [...keys]])
    )
  }
}

export function createEmptyMessageIndexes(): MessageIndexes {
  return {
    byLocalKey: {},
    byServerId: {},
    byClientId: {},
    roomOrder: {}
  }
}

function rank(state: MessageState): number {
  switch (state) {
    case 'queued':
      return 0
    case 'sending':
      return 1
    case 'accepted':
      return 2
    case 'unknown':
      return 2
    case 'failed':
      return 1
    case 'sent':
      return 3
  }
}

function canAdvance(from: MessageState, to: MessageState): boolean {
  if (from === TERMINAL_SENT) {
    // Never degrade sent; only allow identical sent.
    return to === 'sent'
  }
  if (to === 'failed') return from !== 'sent'
  if (to === 'unknown') return from !== 'sent'
  return rank(to) >= rank(from)
}

function ensureRoom(state: MessageIndexes, roomId: string): string[] {
  if (!state.roomOrder[roomId]) state.roomOrder[roomId] = []
  return state.roomOrder[roomId]
}

function indexMessage(state: MessageIndexes, message: Message): void {
  state.byLocalKey[message.localKey] = message
  if (message.serverId) state.byServerId[message.serverId] = message.localKey
  if (message.clientMessageId) state.byClientId[message.clientMessageId] = message.localKey
  const order = ensureRoom(state, message.roomId)
  if (!order.includes(message.localKey)) order.push(message.localKey)
}

function findByClientId(state: MessageIndexes, clientMessageId: string): Message | null {
  const key = state.byClientId[clientMessageId]
  return key ? state.byLocalKey[key] ?? null : null
}

function findByServerId(state: MessageIndexes, serverId: string): Message | null {
  const key = state.byServerId[serverId]
  return key ? state.byLocalKey[key] ?? null : null
}

function sortRoom(state: MessageIndexes, roomId: string): void {
  const order = ensureRoom(state, roomId)
  order.sort((a, b) => {
    const ma = state.byLocalKey[a]
    const mb = state.byLocalKey[b]
    const ta = ma?.serverTime ?? ma?.createdAt ?? 0
    const tb = mb?.serverTime ?? mb?.createdAt ?? 0
    if (ta !== tb) return ta - tb
    return a.localeCompare(b)
  })
}

/** Quoted bubbles pointing at a recalled message must degrade (never keep snippet). */
function degradeQuotes(state: MessageIndexes, messageId: string): void {
  for (const [key, msg] of Object.entries(state.byLocalKey)) {
    if (msg.replyToMessageId !== messageId) continue
    state.byLocalKey[key] = {
      ...msg,
      replyPreview: {
        messageId,
        fromUserId: msg.replyPreview?.fromUserId ?? null,
        kind: msg.replyPreview?.kind ?? null,
        snippet: '',
        recalled: true,
        deleted: msg.replyPreview?.deleted ?? false
      }
    }
  }
}

function mergeOnto(
  existing: Message,
  incoming: Partial<Message>,
  nextState: MessageState
): Message {
  const state = canAdvance(existing.state, nextState) ? nextState : existing.state
  return {
    ...existing,
    ...incoming,
    localKey: existing.localKey,
    state,
    error: state === 'failed' ? incoming.error ?? existing.error : undefined
  }
}

export function messageReducer(
  state: MessageIndexes,
  action: MessageAction
): MessageIndexes {
  if (action.type === 'reset') return createEmptyMessageIndexes()

  const next = cloneIndexes(state)

  switch (action.type) {
    case 'enqueue': {
      indexMessage(next, action.message)
      sortRoom(next, action.message.roomId)
      return next
    }
    case 'mark-sending': {
      const msg = next.byLocalKey[action.localKey]
      if (!msg) return state
      if (!canAdvance(msg.state, 'sending') && msg.state !== 'failed' && msg.state !== 'queued') {
        return state
      }
      next.byLocalKey[action.localKey] = {
        ...msg,
        state: msg.state === 'sent' ? 'sent' : 'sending',
        error: undefined
      }
      return next
    }
    case 'ack': {
      const existing = findByClientId(next, action.clientMessageId)
      if (!existing) return state
      if (existing.state === 'sent') {
        // Late ACK must not degrade sent.
        if (action.serverMsgId && !existing.serverId) {
          const updated = {
            ...existing,
            serverId: action.serverMsgId,
            serverTime: action.serverTs ?? existing.serverTime
          }
          indexMessage(next, updated)
        }
        return next
      }
      const updated = mergeOnto(
        existing,
        {
          serverId: action.serverMsgId ?? existing.serverId,
          serverTime: action.serverTs ?? existing.serverTime
        },
        'accepted'
      )
      indexMessage(next, updated)
      return next
    }
    case 'final': {
      const byServer = action.message.serverId
        ? findByServerId(next, action.message.serverId)
        : null
      const byClient = action.message.clientMessageId
        ? findByClientId(next, action.message.clientMessageId)
        : null
      const existing = byServer ?? byClient

      if (existing) {
        const keepLocal =
          (existing.content.kind === 'rich' || existing.content.kind === 'code') &&
          action.message.content.kind !== existing.content.kind
        const content = keepLocal ? existing.content : action.message.content
        const updated = mergeOnto(
          existing,
          {
            serverId: action.message.serverId ?? existing.serverId,
            clientMessageId: action.message.clientMessageId ?? existing.clientMessageId,
            senderId: action.message.senderId || existing.senderId,
            senderName: action.message.senderName ?? existing.senderName,
            senderAvatar: action.message.senderAvatar ?? existing.senderAvatar,
            content,
            createdAt: existing.createdAt,
            serverTime: action.message.serverTime ?? existing.serverTime,
            replyToMessageId: action.message.replyToMessageId ?? existing.replyToMessageId,
            replyPreview: action.message.replyPreview ?? existing.replyPreview
          },
          'sent'
        )
        indexMessage(next, updated)
        sortRoom(next, updated.roomId)
        // A recall delivered over the realtime channel also arrives as `final`.
        if (content.kind === 'recalled' && updated.serverId) {
          degradeQuotes(next, updated.serverId)
        }
        return next
      }

      indexMessage(next, { ...action.message, state: 'sent' })
      sortRoom(next, action.message.roomId)
      return next
    }
    case 'error': {
      const existing =
        (action.localKey ? next.byLocalKey[action.localKey] : null) ??
        (action.clientMessageId ? findByClientId(next, action.clientMessageId) : null)
      if (!existing) return state
      if (existing.state === 'sent') return state
      next.byLocalKey[existing.localKey] = {
        ...existing,
        state: 'failed',
        error: action.error
      }
      return next
    }
    case 'ack-timeout': {
      const existing = findByClientId(next, action.clientMessageId)
      if (!existing) return state
      if (existing.state === 'sent' || existing.state === 'accepted') return state
      next.byLocalKey[existing.localKey] = {
        ...existing,
        state: 'unknown',
        error: {
          code: 'ack_timeout',
          message: '等待服务器确认超时',
          retryable: true
        }
      }
      return next
    }
    case 'retry': {
      const existing = next.byLocalKey[action.localKey]
      if (!existing) return state
      if (existing.state === 'sent' || existing.state === 'accepted') return state
      next.byLocalKey[action.localKey] = {
        ...existing,
        state: 'queued',
        error: undefined
      }
      return next
    }
    case 'recall': {
      const existing = findByServerId(next, action.serverId)
      if (!existing) return state
      next.byLocalKey[existing.localKey] = {
        ...existing,
        content: {
          kind: 'recalled',
          text: action.placeholder ?? '消息已撤回',
          ...(action.reeditText ? { reeditText: action.reeditText } : {})
        },
        state: existing.state === 'sent' ? 'sent' : existing.state
      }
      degradeQuotes(next, action.serverId)
      return next
    }
    case 'delete': {
      const target =
        (action.localKey ? next.byLocalKey[action.localKey] : undefined) ??
        (action.serverId ? findByServerId(next, action.serverId) ?? undefined : undefined)
      if (!target) return state
      delete next.byLocalKey[target.localKey]
      if (target.serverId) delete next.byServerId[target.serverId]
      if (target.clientMessageId) delete next.byClientId[target.clientMessageId]
      const order = next.roomOrder[target.roomId]
      if (order) {
        const filtered = order.filter((key) => key !== target.localKey)
        if (filtered.length) next.roomOrder[target.roomId] = filtered
        else delete next.roomOrder[target.roomId]
      }
      return next
    }
    case 'history-merge': {
      for (const message of action.messages) {
        const byServer = message.serverId ? findByServerId(next, message.serverId) : null
        const byClient = message.clientMessageId
          ? findByClientId(next, message.clientMessageId)
          : null
        const existing = byServer ?? byClient
        if (existing) {
          const keepLocal =
            (existing.content.kind === 'rich' || existing.content.kind === 'code') &&
            message.content.kind !== existing.content.kind
          const content = keepLocal ? existing.content : message.content
          const updated = mergeOnto(
            existing,
            {
              serverId: message.serverId ?? existing.serverId,
              clientMessageId: message.clientMessageId ?? existing.clientMessageId,
              senderId: message.senderId || existing.senderId,
              senderName: message.senderName ?? existing.senderName,
              senderAvatar: message.senderAvatar ?? existing.senderAvatar,
              content,
              serverTime: message.serverTime ?? existing.serverTime,
              replyToMessageId: message.replyToMessageId ?? existing.replyToMessageId,
              replyPreview: message.replyPreview ?? existing.replyPreview
            },
            'sent'
          )
          indexMessage(next, updated)
        } else {
          indexMessage(next, { ...message, state: 'sent' })
        }
      }
      sortRoom(next, action.roomId)
      return next
    }
    case 'clear-room': {
      const keys = next.roomOrder[action.roomId] ?? []
      for (const key of keys) {
        const msg = next.byLocalKey[key]
        if (!msg) continue
        delete next.byLocalKey[key]
        if (msg.serverId) delete next.byServerId[msg.serverId]
        if (msg.clientMessageId) delete next.byClientId[msg.clientMessageId]
      }
      delete next.roomOrder[action.roomId]
      return next
    }
    default:
      return state
  }
}

export function listRoomMessages(state: MessageIndexes, roomId: string): Message[] {
  const keys = state.roomOrder[roomId] ?? []
  return keys.map((key) => state.byLocalKey[key]).filter((m): m is Message => Boolean(m))
}
