/**
 * Call record cards are written by the chat server as a fixed content token
 * (`DURATION:MM:SS`, `CANCELLED`, `REJECTED`, ...). See
 * devSphere-im/docs/im/call-frontend-integration.md §5.
 */

export const CALL_END_TOKENS = [
  'CANCELLED',
  'REJECTED',
  'MISSED',
  'BUSY',
  'FAILED',
  'LOST'
] as const

export function isCallRecordContent(content: unknown): boolean {
  if (typeof content !== 'string' || !content) return false
  if (content.startsWith('DURATION:')) return true
  return (CALL_END_TOKENS as readonly string[]).includes(content)
}

/** `DURATION:MM:SS` or `DURATION:HH:MM:SS` → `02:13` / `01:02:13`. */
export function formatCallDuration(content: string): string {
  const parts = content.split(':')
  if (parts.length >= 4) {
    return `${parts[1]}:${parts[2]}:${parts[3]}`
  }
  if (parts.length === 3) {
    return `${parts[1]}:${parts[2]}`
  }
  return content.replace(/^DURATION:/, '')
}

export interface CallRecordTextOptions {
  /**
   * Whether the viewer placed the call — controls 已取消 / 对方已取消.
   * Omit it for viewer-neutral copy (conversation previews, history search).
   */
  isSelf?: boolean | null
  /** Fallback when the content is an unrecognized token. */
  fallback?: string
}

export function formatCallRecordText(
  content: unknown,
  options: CallRecordTextOptions = {}
): string {
  const { isSelf = null, fallback = '' } = options
  const text = typeof content === 'string' ? content.trim() : ''
  if (!text) return fallback || '通话记录'

  if (text.startsWith('DURATION:')) {
    return `通话时长 ${formatCallDuration(text)}`
  }

  switch (text) {
    case 'CANCELLED':
      return isSelf === true ? '已取消' : isSelf === false ? '对方已取消' : '通话已取消'
    case 'REJECTED':
      return isSelf === true ? '已拒绝' : isSelf === false ? '对方已拒绝' : '通话已拒绝'
    case 'MISSED':
      return isSelf === true ? '未接来电' : isSelf === false ? '对方未接听' : '未接来电'
    case 'BUSY':
      return isSelf === true ? '对方忙线' : isSelf === false ? '忙线未接' : '对方忙线'
    case 'FAILED':
      return '通话失败'
    case 'LOST':
      return '连接已中断'
    default:
      break
  }

  // Legacy group invite payload kept as JSON in history (doc §5.4).
  if (text.includes('"GROUP_CALL_INVITE"')) {
    return '群聊通话邀请'
  }

  return fallback || text
}
