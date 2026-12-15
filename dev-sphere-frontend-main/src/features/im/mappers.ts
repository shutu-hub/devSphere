import {
  isCallRecordContent,
  formatCallRecordText
} from '../../utils/callRecord'
import { decodeMessageContent, tryIdString } from '../../../shared/codec'
import { toIdString } from '../../../shared/codec'
import type { ConversationDto, MessageDto } from '../../../shared/contracts'
import type {
  Conversation,
  Message,
  ReplyPreview,
  SearchResult,
  SearchResultCategory
} from './types'

/**
 * MessageView string `kind` → legacy wire type. Server-written call cards use
 * CALL_AUDIO/CALL_VIDEO (see docs/im/contracts/examples/message-kinds.json);
 * without this mapping they degrade to raw TEXT.
 */
const CALL_RECORD_WIRE_TYPES: Record<string, number> = {
  GROUP_CALL_INVITE: 7,
  CALL_AUDIO: 8,
  VOICE_CALL: 8,
  CALL_VIDEO: 9,
  VIDEO_CALL: 9,
  VOICE_LEGACY: 4,
  VIDEO_LEGACY: 5
}

function parseTime(value: string | number | undefined): number {
  if (typeof value === 'number' && Number.isFinite(value)) return value
  if (typeof value === 'string' && value) {
    const asNum = Number(value)
    if (Number.isFinite(asNum) && /^\d+$/.test(value)) return asNum
    const parsed = Date.parse(value)
    if (Number.isFinite(parsed)) return parsed
  }
  return Date.now()
}

/** Call cards / invites persist raw tokens; conversation previews must read human. */
export function formatPreviewText(content: string): string {
  if (!content) return ''
  if (isCallRecordContent(content) || content.includes('"GROUP_CALL_INVITE"')) {
    return formatCallRecordText(content, { fallback: content })
  }
  return content
}

export function mapConversationDto(dto: ConversationDto): Conversation {
  return {
    id: toIdString(dto.id),
    type: dto.type,
    name: dto.roomName || '未命名会话',
    avatar: dto.avatar || '',
    peerUserId: tryIdString(dto.userId) ?? undefined,
    lastContent: formatPreviewText(dto.content || ''),
    activeTime: parseTime(dto.activeTime),
    unreadNum: Number(dto.unreadNum) || 0,
    memberCount: dto.memberCount,
    latestMessageSeq: dto.latestMessageSeq,
    readSeq: dto.readSeq
  }
}

export function mapMessageDto(dto: MessageDto): Message {
  const serverId = toIdString(dto.message.id)
  const roomId = toIdString(dto.roomId)
  const senderId = toIdString(dto.fromUser.uid)
  const clientMessageId = dto.tempId ? String(dto.tempId) : undefined
  const createdAt = parseTime(dto.message.sendTime)

  return {
    localKey: `srv_${serverId}`,
    clientMessageId,
    serverId,
    roomId,
    senderId,
    senderName: dto.fromUser.username,
    senderAvatar: dto.fromUser.avatar,
    content: decodeMessageContent(dto.message.type, dto.message.content),
    state: 'sent',
    createdAt,
    serverTime: createdAt,
    messageSeq: dto.messageSeq,
    replyToMessageId: dto.replyToMessageId ? String(dto.replyToMessageId) : undefined,
    replyPreview: mapReplyPreview(dto)
  }
}

function mapReplyPreview(dto: MessageDto): ReplyPreview | undefined {
  const preview = dto.replyPreview
  if (!preview) {
    return dto.replyToMessageId
      ? {
          messageId: String(dto.replyToMessageId),
          snippet: '',
          recalled: false,
          deleted: false
        }
      : undefined
  }
  const recalled = Boolean(preview.recalled)
  const deleted = Boolean(preview.deleted)
  return {
    messageId: String(preview.messageId ?? dto.replyToMessageId ?? ''),
    fromUserId: preview.fromUserId != null ? String(preview.fromUserId) : null,
    kind: preview.kind ?? null,
    snippet: recalled || deleted ? '' : String(preview.snippet ?? ''),
    recalled,
    deleted
  }
}

/** Accept legacy MessageDto or im/v1 MessageView from WS MESSAGE_CREATED. */
export function mapIncomingMessageRaw(raw: unknown): Message {
  const obj = (raw ?? {}) as Record<string, unknown>
  if (obj.fromUser && obj.message) {
    return mapMessageDto(raw as MessageDto)
  }
  // MessageView → temporary MessageDto-compatible mapping
  const roomId = toIdString(obj.roomId)
  const messageId = toIdString(obj.messageId)
  const fromUserId = toIdString(obj.fromUserId)
  const status = String(obj.status ?? 'NORMAL')
  const kind = String(obj.kind ?? 'TEXT')
  const body = (obj.body ?? {}) as Record<string, unknown>
  let wireType = 1
  let content = ''
  if (status === 'RECALLED' || kind === 'RECALL_LEGACY') {
    wireType = 2
    content = '消息已撤回'
  } else if (kind === 'IMAGE') {
    wireType = 3
    const att = Array.isArray(body.attachments) ? (body.attachments[0] as Record<string, unknown>) : null
    content = JSON.stringify({
      v: 1,
      kind: 'image',
      url: '',
      attachmentId: att?.attachmentId,
      name: att?.name,
      mime: att?.mimeType
    })
  } else if (kind === 'FILE') {
    wireType = 6
    const att = Array.isArray(body.attachments) ? (body.attachments[0] as Record<string, unknown>) : null
    content = JSON.stringify({
      v: 1,
      kind: 'file',
      url: '',
      attachmentId: att?.attachmentId,
      name: att?.name ?? 'file',
      size: Number(att?.sizeBytes) || 0,
      mime: att?.mimeType,
      sha256: att?.sha256
    })
  } else if (kind === 'CODE') {
    const language = body.language != null ? String(body.language) : ''
    const code = body.code != null ? String(body.code) : ''
    content = language ? `\`\`\`${language}\n${code}\n\`\`\`` : `\`\`\`\n${code}\n\`\`\``
  } else if (CALL_RECORD_WIRE_TYPES[kind] != null) {
    // Call record / invite cards keep the raw token in body.text.
    wireType = CALL_RECORD_WIRE_TYPES[kind]!
    content = body.text != null ? String(body.text) : ''
  } else {
    content = body.text != null ? String(body.text) : ''
  }

  return mapMessageDto({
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
    replyToMessageId:
      obj.replyToMessageId != null ? String(obj.replyToMessageId) : undefined,
    replyPreview: readReplyPreview(obj.replyPreview)
  })
}

function readReplyPreview(raw: unknown): MessageDto['replyPreview'] {
  if (!raw || typeof raw !== 'object') return undefined
  const preview = raw as Record<string, unknown>
  const messageId = tryIdString(preview.messageId)
  if (!messageId) return undefined
  const recalled = Boolean(preview.recalled)
  const deleted = Boolean(preview.deleted)
  return {
    messageId,
    fromUserId: tryIdString(preview.fromUserId),
    kind: preview.kind != null ? String(preview.kind) : null,
    snippet: recalled || deleted ? '' : String(preview.snippet ?? ''),
    recalled,
    deleted
  }
}

function searchCategoryOf(content: Message['content']): {
  category: SearchResultCategory
  thumbnailUrl?: string
} {
  switch (content.kind) {
    case 'image':
      return { category: 'image', thumbnailUrl: content.url }
    case 'file':
      return { category: 'file' }
    case 'code':
      return { category: 'code' }
    case 'rich': {
      const image = content.attachments.find((item) => item.kind === 'image')
      if (image) return { category: 'image', thumbnailUrl: image.url }
      if (content.attachments.some((item) => item.kind === 'file')) return { category: 'file' }
      return { category: 'text' }
    }
    case 'text':
      return { category: 'text' }
    default:
      return { category: 'other' }
  }
}

export function mapSearchResults(roomId: string, items: MessageDto[]): SearchResult[] {
  return items.map((item) => {
    const mapped = mapMessageDto(item)
    const summary =
      mapped.content.kind === 'code'
        ? mapped.content.code.slice(0, 80)
        : summarizeContent(mapped)
    const { category, thumbnailUrl } = searchCategoryOf(mapped.content)

    return {
      roomId: toIdString(roomId),
      messageId: mapped.serverId ?? mapped.localKey,
      senderId: mapped.senderId,
      senderName: mapped.senderName ?? mapped.senderId,
      senderAvatar: mapped.senderAvatar,
      summary,
      createdAt: mapped.createdAt,
      category,
      thumbnailUrl,
      locateLimited: true as const
    }
  })
}

export function summarizeContent(message: Message): string {
  switch (message.content.kind) {
    case 'text':
      return message.content.text
    case 'code':
      return `[代码] ${message.content.language ?? ''}`.trim()
    case 'image':
      return '[图片]'
    case 'file':
      return `[文件] ${message.content.name}`
    case 'rich': {
      const text = message.content.text.trim()
      const images = message.content.attachments.filter((item) => item.kind === 'image').length
      const files = message.content.attachments.filter((item) => item.kind === 'file')
      const extras: string[] = []
      if (images > 0) extras.push(images === 1 ? '[图片]' : `[图片x${images}]`)
      if (files.length === 1) extras.push(`[文件] ${files[0]!.name}`)
      else if (files.length > 1) extras.push(`[文件x${files.length}]`)
      return [text, ...extras].filter(Boolean).join(' ') || '[附件]'
    }
    case 'recalled':
      return message.content.text
    case 'call-record':
      return formatCallRecordText(message.content.summary, {
        fallback: message.content.summary
      })
    case 'unsupported':
      return message.content.summary
  }
}
