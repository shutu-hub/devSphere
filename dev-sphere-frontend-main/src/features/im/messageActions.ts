import type { Message, MessageContent } from './types'

/** Default frontend recall window; backend rules still win on API errors. */
export const RECALL_WINDOW_MS = 2 * 60 * 1000

export const MESSAGE_ACTION_COPY = {
  recallTitle: '撤回消息',
  recallConfirm: '确定要撤回这条消息吗？',
  recallCancel: '取消',
  recallConfirmAction: '确定撤回',
  recalledPlaceholder: '消息已撤回',
  recalledBySelf: '你撤回了一条消息',
  reedit: '重新编辑',
  recallFail: '撤回失败，请稍后重试',
  recallExpired: '该消息已超过可撤回时间',
  recallNoPermission: '无权撤回该消息',
  recallNotFound: '消息不存在或已被撤回',
  recallRestricted: '仅可撤回自己 2 分钟内的消息',
  comingSoon: '功能即将开放',
  copied: '已复制',
  copyFail: '复制失败',
  forwardUnsupported: '图片与文件转发暂未开放',
  translateUnsupported: '仅支持文本与代码',
  capabilityLocked: '该功能暂未开放',
  deleteTitle: '删除消息',
  deleteConfirm: '删除后仅自己不可见，对方仍可查看',
  deleteConfirmAction: '删除',
  deleteFail: '删除失败，请稍后重试',
  favoriteAdded: '已收藏',
  favoriteRemoved: '已取消收藏',
  quoteRecalled: '原消息已撤回',
  quoteDeleted: '原消息已删除'
} as const

/** Milliseconds of drift tolerance when checking the 2-minute recall window. */
export const RECALL_CLOCK_SKEW_MS = 5_000

export type MessageActionId =
  | 'copy'
  | 'enlarge'
  | 'translate'
  | 'search'
  | 'forward'
  | 'favorite'
  | 'multiSelect'
  | 'remind'
  | 'quote'
  | 'recall'
  | 'delete'
  | 'previewImage'
  | 'saveImage'
  | 'openFile'
  | 'download'
  | 'play'
  | 'toText'
  | 'viewRecalled'

export type MessageActionIcon =
  | 'copy'
  | 'zoom'
  | 'search'
  | 'send'
  | 'star'
  | 'check'
  | 'bell'
  | 'quote'
  | 'undo'
  | 'trash'
  | 'image'
  | 'download'
  | 'folder'
  | 'play'
  | 'code'
  | 'more'

export interface MessageActionItem {
  id: MessageActionId
  label: string
  icon: MessageActionIcon
  danger?: boolean
  disabled?: boolean
  disabledReason?: string
  /** Items with the same group stay together; separators render between groups. */
  group: 'content' | 'share' | 'manage' | 'danger'
}

export function isSystemLikeMessage(message: Message): boolean {
  return message.content.kind === 'unsupported' && message.senderId === 'system'
}

export function isRecalledMessage(message: Message): boolean {
  return message.content.kind === 'recalled'
}

export function getMessageCreatedAt(message: Message): number {
  return message.serverTime ?? message.createdAt
}

export function isRecallExpired(
  message: Message,
  now = Date.now() + RECALL_CLOCK_SKEW_MS
): boolean {
  return now - getMessageCreatedAt(message) > RECALL_WINDOW_MS
}

export function canRecallMessage(message: Message, selfId: string, now = Date.now()): boolean {
  if (!selfId || message.senderId !== selfId) return false
  if (!message.serverId) return false
  if (isRecalledMessage(message)) return false
  if (isSystemLikeMessage(message)) return false
  if (message.state === 'failed' || message.state === 'queued' || message.state === 'sending') {
    return false
  }
  return !isRecallExpired(message, now)
}

export function getCopyableText(content: MessageContent): string | null {
  switch (content.kind) {
    case 'text':
      return content.text
    case 'code':
      return content.code
    case 'recalled':
      return content.text
    case 'file':
      return content.name
    case 'image':
      return content.name || content.url || null
    case 'rich': {
      const text = content.text.trim()
      if (text) return text
      return content.attachments.map((item) => item.name).join('\n') || null
    }
    case 'call-record':
      return content.summary
    case 'unsupported':
      return content.summary
    default:
      return null
  }
}

function pushItem(
  items: MessageActionItem[],
  item: MessageActionItem,
  enabled: boolean
): void {
  if (enabled) items.push(item)
}

export function buildMessageActionItems(
  message: Message,
  selfId: string,
  now = Date.now(),
  options: { favorited?: boolean; capabilityLocked?: boolean } = {}
): MessageActionItem[] {
  if (isRecalledMessage(message)) {
    return [
      {
        id: 'viewRecalled',
        label: '查看详情',
        icon: 'more',
        group: 'content',
        disabled: true,
        disabledReason: MESSAGE_ACTION_COPY.recalledPlaceholder
      }
    ]
  }

  const kind = message.content.kind
  const isSelf = message.senderId === selfId
  const isSystem = isSystemLikeMessage(message)
  const isCallRecord = kind === 'call-record'
  const multiline = kind === 'text' || kind === 'code' || kind === 'rich'
  const canForward = kind === 'text' || kind === 'code' || kind === 'rich'
  const items: MessageActionItem[] = []
  const capabilityLocked = Boolean(options.capabilityLocked)

  /* ---------------------------------------------------------------- copy ---- */
  const copyable = getCopyableText(message.content)
  pushItem(
    items,
    { id: 'copy', label: '复制', icon: 'copy', group: 'content' },
    Boolean(copyable)
  )

  /* -------------------------------------------------------------- enlarge ---- */
  if (!isSystem && !isCallRecord) {
    pushItem(
      items,
      { id: 'enlarge', label: '放大阅读', icon: 'zoom', group: 'content' },
      multiline || kind === 'image'
    )
  }

  /* ------------------------------------------------------------- translate -- */
  if (!isSystem && !isCallRecord && kind !== 'image' && kind !== 'file') {
    pushItem(
      items,
      {
        id: 'translate',
        label: '翻译',
        icon: 'code',
        group: 'content',
        disabled: capabilityLocked,
        disabledReason: capabilityLocked ? MESSAGE_ACTION_COPY.capabilityLocked : undefined
      },
      true
    )
  }

  /* ---------------------------------------------------------------- search -- */
  pushItem(items, { id: 'search', label: '搜一搜', icon: 'search', group: 'content' }, true)

  /* --------------------------------------------------------- media actions -- */
  if (kind === 'image' && message.content.url) {
    pushItem(
      items,
      { id: 'previewImage', label: '查看大图', icon: 'image', group: 'content' },
      true
    )
    pushItem(items, { id: 'saveImage', label: '保存图片', icon: 'download', group: 'content' }, true)
  }
  if (kind === 'file') {
    pushItem(items, { id: 'openFile', label: '打开', icon: 'folder', group: 'content' }, true)
    pushItem(items, { id: 'download', label: '下载', icon: 'download', group: 'content' }, true)
  }
  if (kind === 'rich') {
    const image = message.content.attachments.find((item) => item.kind === 'image')
    const file = message.content.attachments.find((item) => item.kind === 'file')
    pushItem(
      items,
      { id: 'previewImage', label: '查看大图', icon: 'image', group: 'content' },
      Boolean(image?.url)
    )
    pushItem(items, { id: 'saveImage', label: '保存图片', icon: 'download', group: 'content' }, Boolean(image))
    pushItem(items, { id: 'download', label: '下载文件', icon: 'download', group: 'content' }, Boolean(file))
  }

  /* --------------------------------------------------------------- share ---- */
  if (!isSystem) {
    if (canForward) {
      pushItem(
        items,
        {
          id: 'forward',
          label: '转发',
          icon: 'send',
          group: 'share',
          disabled: capabilityLocked,
          disabledReason: capabilityLocked
            ? MESSAGE_ACTION_COPY.capabilityLocked
            : MESSAGE_ACTION_COPY.forwardUnsupported
        },
        true
      )
    } else if (kind === 'image' || kind === 'file') {
      // Doc §4: image/file forwarding is unavailable this release — greyed out.
      pushItem(
        items,
        {
          id: 'forward',
          label: '转发',
          icon: 'send',
          group: 'share',
          disabled: true,
          disabledReason: MESSAGE_ACTION_COPY.forwardUnsupported
        },
        true
      )
    }

    const favorited = Boolean(options.favorited)
    pushItem(
      items,
      {
        id: 'favorite',
        label: favorited ? '取消收藏' : '收藏',
        icon: 'star',
        group: 'share',
        disabled: capabilityLocked,
        disabledReason: capabilityLocked ? MESSAGE_ACTION_COPY.capabilityLocked : undefined
      },
      true
    )
  }

  /* -------------------------------------------------------------- manage ---- */
  if (!isSystem) {
    pushItem(items, { id: 'multiSelect', label: '多选', icon: 'check', group: 'manage' }, true)
    pushItem(
      items,
      {
        id: 'remind',
        label: '提醒',
        icon: 'bell',
        group: 'manage',
        disabled: capabilityLocked,
        disabledReason: capabilityLocked ? MESSAGE_ACTION_COPY.capabilityLocked : undefined
      },
      true
    )
    pushItem(items, { id: 'quote', label: '引用', icon: 'quote', group: 'manage' }, true)
  }

  /* --------------------------------------------------------------- danger --- */
  if (isSelf) {
    const allowed = canRecallMessage(message, selfId, now)
    if (allowed) {
      pushItem(
        items,
        { id: 'recall', label: '撤回', icon: 'undo', danger: true, group: 'danger' },
        true
      )
    } else if (message.serverId && !isRecalledMessage(message) && isRecallExpired(message, now)) {
      pushItem(
        items,
        {
          id: 'recall',
          label: '撤回',
          icon: 'undo',
          danger: true,
          group: 'danger',
          disabled: true,
          disabledReason: MESSAGE_ACTION_COPY.recallExpired
        },
        true
      )
    }
  }

  pushItem(
    items,
    { id: 'delete', label: '删除', icon: 'trash', danger: true, group: 'danger' },
    true
  )

  return items
}

export function groupMessageActionItems(
  items: MessageActionItem[]
): MessageActionItem[][] {
  const order: MessageActionItem['group'][] = ['content', 'share', 'manage', 'danger']
  return order
    .map((group) => items.filter((item) => item.group === group))
    .filter((group) => group.length > 0)
}

export function formatRecallError(err: unknown): string {
  const message =
    err && typeof err === 'object' && 'message' in err && typeof err.message === 'string'
      ? err.message
      : err instanceof Error
        ? err.message
        : ''

  if (/超时|timeout|network|断网|Failed to fetch|ECONN/i.test(message)) {
    return MESSAGE_ACTION_COPY.recallFail
  }
  if (/无权|无权限|permission|forbidden|403/i.test(message)) {
    return MESSAGE_ACTION_COPY.recallNoPermission
  }
  if (/不存在|not\s*found|404/i.test(message)) {
    return MESSAGE_ACTION_COPY.recallNotFound
  }
  if (/超过|过期|expire|time\s*limit|too\s*late/i.test(message)) {
    return MESSAGE_ACTION_COPY.recallExpired
  }
  if (
    message &&
    !/Error invoking remote method|https?:\/\//i.test(message) &&
    !message.includes('at ')
  ) {
    return message.trim()
  }
  return MESSAGE_ACTION_COPY.recallFail
}

export function prefersActionSheet(): boolean {
  if (typeof window === 'undefined') return false
  return (
    window.matchMedia('(pointer: coarse)').matches ||
    window.innerWidth <= 720
  )
}
