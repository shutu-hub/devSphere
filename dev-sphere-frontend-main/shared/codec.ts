/**
 * ID / JSON / message content codec helpers.
 * Large integers must never be JSON.parse'd into unsafe numbers then "fixed".
 */

import {
  MessageContentType,
  type FileMessagePayloadV1,
  type ImageMessagePayloadV1,
  type MessageContentTypeCode
} from './protocol'

const SAFE_INTEGER_RE = /^-?\d+$/
const UNSAFE_INT_IN_JSON_RE =
  /"(?:\\.|[^"\\])*"|'[^']*'|([+-]?(?:0|[1-9]\d+))(?=\s*[,}\]])/g

export function toIdString(value: unknown): string {
  if (typeof value === 'string') return value
  if (typeof value === 'number' && Number.isSafeInteger(value)) return String(value)
  if (typeof value === 'bigint') return value.toString()
  throw new Error('Unsafe or invalid id value')
}

export function assertIdString(value: unknown, field = 'id'): string {
  if (typeof value !== 'string' || value.length === 0) {
    throw new Error(`${field} must be a non-empty string`)
  }
  return value
}

export function tryIdString(value: unknown): string | null {
  try {
    if (value == null) return null
    return toIdString(value)
  } catch {
    return null
  }
}

/**
 * Protect integer-looking literals that exceed MAX_SAFE_INTEGER by quoting them
 * before JSON.parse. Nested string contents are left untouched.
 */
export function parseJsonProtectingIds(text: string): unknown {
  const protectedText = text.replace(UNSAFE_INT_IN_JSON_RE, (match, intLiteral: string | undefined) => {
    if (intLiteral == null) return match
    if (!SAFE_INTEGER_RE.test(intLiteral)) return match
    try {
      const asNum = Number(intLiteral)
      if (Number.isSafeInteger(asNum)) return match
      return `"${intLiteral}"`
    } catch {
      return `"${intLiteral}"`
    }
  })

  return JSON.parse(protectedText, (_key, value) => {
    if (typeof value === 'number' && !Number.isSafeInteger(value)) {
      throw new Error('Unsafe numeric id encountered; use string ids')
    }
    return value
  })
}

export function normalizeWsData(data: unknown): unknown {
  if (typeof data !== 'string') return data
  const trimmed = data.trim()
  if (!trimmed) return data
  if (!(trimmed.startsWith('{') || trimmed.startsWith('['))) return data
  try {
    return parseJsonProtectingIds(trimmed)
  } catch {
    return data
  }
}

export interface SerializedWindowBounds {
  x: number
  y: number
  width: number
  height: number
  isMaximized: boolean
}

export function serializeWindowBounds(input: SerializedWindowBounds): SerializedWindowBounds {
  return {
    x: Math.round(input.x),
    y: Math.round(input.y),
    width: Math.max(1, Math.round(input.width)),
    height: Math.max(1, Math.round(input.height)),
    isMaximized: Boolean(input.isMaximized)
  }
}

export function deserializeWindowBounds(raw: unknown): SerializedWindowBounds | null {
  if (!raw || typeof raw !== 'object') return null
  const value = raw as Record<string, unknown>
  const x = Number(value.x)
  const y = Number(value.y)
  const width = Number(value.width)
  const height = Number(value.height)
  if (![x, y, width, height].every((n) => Number.isFinite(n))) return null
  return serializeWindowBounds({
    x,
    y,
    width,
    height,
    isMaximized: Boolean(value.isMaximized)
  })
}

export type RichAttachmentKind = 'image' | 'file'

/** One attachment inside a rich (text + attachments) message. */
export interface RichMessageAttachment {
  key: string
  kind: RichAttachmentKind
  url: string
  name: string
  size?: number
  mime?: string
  attachmentId?: string
  sha256?: string
  width?: number
  height?: number
}

export interface RichMessagePayloadV1 {
  v: 1
  kind: 'rich'
  text: string
  attachments: RichMessageAttachment[]
}

export type DecodedMessageContent =
  | { kind: 'text'; text: string }
  | { kind: 'code'; code: string; language?: string }
  | {
      kind: 'image'
      url: string
      width?: number
      height?: number
      attachmentId?: string
      name?: string
      mime?: string
    }
  | {
      kind: 'file'
      url: string
      name: string
      size?: number
      mime?: string
      attachmentId?: string
      sha256?: string
    }
  | { kind: 'rich'; text: string; attachments: RichMessageAttachment[] }
  | { kind: 'recalled'; text: string; reeditText?: string }
  | { kind: 'call-record'; summary: string; callId?: string; media?: 'audio' | 'video' }
  | { kind: 'unsupported'; rawType: number; summary: string }

const CODE_FENCE_RE = /^```(\w+)?\r?\n([\s\S]*?)\r?\n```$/

/** Server-written call record tokens (`examples/message-kinds.json#callRecordTokens`). */
const CALL_RECORD_TOKENS = ['CANCELLED', 'REJECTED', 'MISSED', 'BUSY', 'FAILED', 'LOST']

function isCallRecordToken(content: string): boolean {
  const text = content.trim()
  if (!text) return false
  if (text.startsWith('DURATION:')) return true
  return CALL_RECORD_TOKENS.includes(text)
}

export function encodeTextContent(text: string): string {
  return text
}

export function encodeCodeContent(code: string, language = 'text'): string {
  return `\`\`\`${language}\n${code}\n\`\`\``
}

export function encodeFileContent(payload: FileMessagePayloadV1): string {
  return JSON.stringify(payload)
}

export function encodeImageContent(payload: ImageMessagePayloadV1 | string): string {
  if (typeof payload === 'string') return payload
  return JSON.stringify(payload)
}

export function encodeRichContent(payload: RichMessagePayloadV1): string {
  return JSON.stringify(payload)
}

export function decodeMessageContent(
  wireType: number,
  rawContent: unknown
): DecodedMessageContent {
  const content = typeof rawContent === 'string' ? rawContent : String(rawContent ?? '')

  if (wireType === MessageContentType.RECALL) {
    return { kind: 'recalled', text: content || '消息已撤回' }
  }

  if (wireType === MessageContentType.IMAGE) {
    return decodeImageContent(content)
  }

  if (wireType === MessageContentType.FILE) {
    return decodeFileContent(content)
  }

  // Server-written call record cards (VOICE_CALL = 8, VIDEO_CALL = 9).
  if (
    wireType === MessageContentType.VOICE_CALL ||
    wireType === MessageContentType.VIDEO_CALL
  ) {
    return {
      kind: 'call-record',
      summary: content || '通话记录',
      media: wireType === MessageContentType.VIDEO_CALL ? 'video' : 'audio'
    }
  }

  if (
    wireType === MessageContentType.GROUP_CALL_INVITE ||
    wireType === MessageContentType.VOICE ||
    wireType === MessageContentType.VIDEO
  ) {
    return {
      kind: 'call-record',
      summary: content || '通话记录'
    }
  }

  if (wireType === MessageContentType.TEXT) {
    // Legacy group-call invites degrade to TEXT on history reads; content keeps
    // the JSON token (doc §5.4).
    if (content.includes('"GROUP_CALL_INVITE"')) {
      return { kind: 'call-record', summary: content }
    }
    // Legacy call cards were persisted as TEXT (old frontend type mapping).
    // Fall back to the content token exactly as call-frontend-integration §5.2.
    if (isCallRecordToken(content)) {
      return { kind: 'call-record', summary: content }
    }
    const rich = decodeRichContent(content)
    if (rich) return rich
    const fence = content.match(CODE_FENCE_RE)
    if (fence) {
      return {
        kind: 'code',
        language: fence[1] || undefined,
        code: fence[2] ?? ''
      }
    }
    return { kind: 'text', text: content }
  }

  // Legacy frontend FILE=4 may appear in old clients; treat URL-looking as file.
  if (wireType === 4 && looksLikeUrl(content)) {
    return decodeFileContent(content)
  }

  return {
    kind: 'unsupported',
    rawType: wireType,
    summary: content ? truncate(content, 80) : `不支持的消息类型 (${wireType})`
  }
}

export function decodeRichContent(content: string): Extract<DecodedMessageContent, { kind: 'rich' }> | null {
  const parsed = tryParseJson(content)
  if (!parsed || typeof parsed !== 'object') return null
  const obj = parsed as Record<string, unknown>
  if (obj.kind !== 'rich' || !Array.isArray(obj.attachments)) return null
  const attachments = obj.attachments.flatMap((raw): RichMessageAttachment[] => {
    if (!raw || typeof raw !== 'object') return []
    const item = raw as Record<string, unknown>
    const kind = item.kind === 'image' ? 'image' : item.kind === 'file' ? 'file' : null
    if (!kind) return []
    const url = typeof item.url === 'string' ? item.url : ''
    const attachmentId = typeof item.attachmentId === 'string' ? item.attachmentId : undefined
    if (!url && !attachmentId) return []
    const key =
      typeof item.key === 'string' && item.key
        ? item.key
        : `${kind}_${attachmentId || url}`
    return [
      {
        key,
        kind,
        url,
        name:
          typeof item.name === 'string'
            ? item.name
            : url
              ? basename(url)
              : kind === 'image'
                ? '图片'
                : '文件',
        size: toOptionalNumber(item.size),
        mime: typeof item.mime === 'string' ? item.mime : undefined,
        attachmentId,
        sha256: typeof item.sha256 === 'string' ? item.sha256 : undefined,
        width: toOptionalNumber(item.width),
        height: toOptionalNumber(item.height)
      }
    ]
  })
  if (!attachments.length) return null
  return {
    kind: 'rich',
    text: typeof obj.text === 'string' ? obj.text : '',
    attachments
  }
}

function decodeImageContent(content: string): DecodedMessageContent {
  const parsed = tryParseJson(content)
  if (parsed && typeof parsed === 'object') {
    const obj = parsed as Record<string, unknown>
    const attachmentId =
      typeof obj.attachmentId === 'string' ? obj.attachmentId : undefined
    if (typeof obj.url === 'string' || attachmentId) {
      return {
        kind: 'image',
        url: typeof obj.url === 'string' ? obj.url : '',
        width: toOptionalNumber(obj.width),
        height: toOptionalNumber(obj.height),
        attachmentId,
        name: typeof obj.name === 'string' ? obj.name : undefined,
        mime: typeof obj.mime === 'string' ? obj.mime : undefined
      }
    }
  }
  if (looksLikeUrl(content)) {
    return { kind: 'image', url: content }
  }
  return { kind: 'unsupported', rawType: MessageContentType.IMAGE, summary: '无效图片消息' }
}

function decodeFileContent(content: string): DecodedMessageContent {
  const parsed = tryParseJson(content)
  if (parsed && typeof parsed === 'object') {
    const obj = parsed as Record<string, unknown>
    const attachmentId =
      typeof obj.attachmentId === 'string' ? obj.attachmentId : undefined
    if (
      (obj.kind === 'file' && (typeof obj.url === 'string' || attachmentId) && typeof obj.name === 'string') ||
      typeof obj.url === 'string' ||
      attachmentId
    ) {
      return {
        kind: 'file',
        url: typeof obj.url === 'string' ? obj.url : '',
        name:
          typeof obj.name === 'string'
            ? obj.name
            : typeof obj.url === 'string'
              ? basename(obj.url)
              : 'file',
        size: toOptionalNumber(obj.size),
        mime: typeof obj.mime === 'string' ? obj.mime : undefined,
        attachmentId,
        sha256: typeof obj.sha256 === 'string' ? obj.sha256 : undefined
      }
    }
  }
  if (looksLikeUrl(content)) {
    return { kind: 'file', url: content, name: basename(content) }
  }
  return { kind: 'unsupported', rawType: MessageContentType.FILE, summary: '无效文件消息' }
}

export function contentToWireType(content: DecodedMessageContent): MessageContentTypeCode {
  switch (content.kind) {
    case 'text':
    case 'code':
      return MessageContentType.TEXT
    case 'image':
      return MessageContentType.IMAGE
    case 'file':
      return MessageContentType.FILE
    case 'rich':
      return MessageContentType.TEXT
    case 'recalled':
      return MessageContentType.RECALL
    case 'call-record':
      return MessageContentType.GROUP_CALL_INVITE
    default:
      return MessageContentType.TEXT
  }
}

export function encodeOutboundContent(content: DecodedMessageContent): string {
  switch (content.kind) {
    case 'text':
      return encodeTextContent(content.text)
    case 'code':
      return encodeCodeContent(content.code, content.language)
    case 'image':
      return encodeImageContent({
        v: 1,
        kind: 'image',
        url: content.url,
        width: content.width,
        height: content.height
      })
    case 'file':
      return encodeFileContent({
        v: 1,
        kind: 'file',
        url: content.url,
        name: content.name,
        size: content.size ?? 0,
        mime: content.mime
      })
    case 'rich':
      return encodeRichContent({
        v: 1,
        kind: 'rich',
        text: content.text,
        attachments: content.attachments
      })
    case 'recalled':
      return content.text
    case 'call-record':
      return content.summary
    case 'unsupported':
      return content.summary
  }
}

function tryParseJson(text: string): unknown {
  const trimmed = text.trim()
  if (!(trimmed.startsWith('{') || trimmed.startsWith('['))) return null
  try {
    return parseJsonProtectingIds(trimmed)
  } catch {
    return null
  }
}

function looksLikeUrl(value: string): boolean {
  return (
    /^(https?:)?\/\//i.test(value) ||
    value.startsWith('app://') ||
    value.startsWith('/api/') ||
    // App-served assets (stickers, design assets) use root-relative paths.
    value.startsWith('/design-assets/')
  )
}

function basename(url: string): string {
  try {
    const path = url.split('?')[0] ?? url
    const parts = path.split('/')
    return parts[parts.length - 1] || 'file'
  } catch {
    return 'file'
  }
}

function toOptionalNumber(value: unknown): number | undefined {
  if (typeof value === 'number' && Number.isFinite(value)) return value
  if (typeof value === 'string' && value.trim() && Number.isFinite(Number(value))) {
    return Number(value)
  }
  return undefined
}

function truncate(value: string, max: number): string {
  return value.length <= max ? value : `${value.slice(0, max)}…`
}
