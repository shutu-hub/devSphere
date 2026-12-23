import { ChatApiError } from '../../shared/api/chat';
import type { MessageView, RoomSummary, UserProfile } from '../../shared/api/chat-types';
import { messagePreviewForContent } from '../../shared/lib/file-content';

const MESSAGES: Record<string, string> = {
  invalid_request: '请检查输入内容。',
  invalid_json: '请求格式不正确。',
  unsupported_media_type: '请求格式不受支持。',
  payload_too_large: '输入内容过长。',
  not_room_member: '你已不在该会话中。',
  room_not_found: '会话不存在。',
  muted: '你已被禁言，暂时无法发送消息。',
  mute_all_active: '全员禁言中，暂时无法发送消息。',
  message_conflict: '该消息标识已用于不同内容。',
  message_in_progress: '消息仍在处理中，请稍后重试。',
  message_queue_unavailable: '消息队列暂时不可用，请稍后重试。',
  message_state_unavailable: '消息状态暂时不可用，请稍后重试。',
  message_pending_persistence: '消息尚未完成保存，请稍后重试。',
  message_not_found: '消息不存在。',
  message_not_visible: '你看不到这条消息。',
  message_recall_forbidden: '无法撤回这条消息。',
  membership_epoch_conflict: '成员状态已变化，请刷新后重试。',
  acl_version_conflict: '群状态已变化，请刷新后重试。',
  profile_version_conflict: '群资料已更新，请刷新后重试。',
  owner_cannot_leave: '群主不能退出会话。',
  owner_cannot_be_removed: '群主不能被移除。',
  owner_cannot_be_muted: '群主不能被禁言。',
  friendship_required: '你们当前不是好友。',
  friend_request_unavailable: '暂时无法发送好友申请。',
  contact_request_conflict: '该申请已处理或不存在。',
  contact_request_not_found: '该申请已处理或不存在。',
  not_group_room: '仅群聊支持此操作。',
  direct_members_immutable: '该会话不支持此操作。',
  member_exists: '对方已在群聊中。',
  member_not_found: '该成员已不在群聊中。',
  room_member_limit: '群成员已达上限。',
  invalid_member: '所选用户无效。',
  forbidden: '没有权限执行此操作。',
  invalid_content_type: '暂不支持该消息类型。',
  invalid_content: '消息内容格式不正确。',
  file_unavailable: '文件不可用。',
  sticker_favorite_source_not_visible: '当前消息无法收藏为表情。',
  sticker_favorite_version_conflict: '表情收藏状态已变化，请刷新后重试。',
  invalid_cursor: '会话数据已变化，正在重新同步。',
  sync_in_progress: '正在重新同步会话。',
  sync_incomplete: '同步尚未完成，请稍后重试。',
  sync_pending: '操作已提交，列表尚未更新。',
  sync_response_too_large: '同步数据过大，请稍后重试。',
  unauthorized: '会话已过期，请重新登录。',
  invalid_refresh_token: '会话已过期，请重新登录。',
  dependency_unavailable: '服务暂时不可用，请稍后重试。',
  network_error: '无法连接服务，请检查网络或后端。',
  timeout: '请求超时。',
  cancelled: '请求已取消。',
  storage_failed: '消息无法保存到本地。',
  unconfirmed: '结果待确认。',
  protocol_mismatch: '当前客户端与服务版本不兼容，请更新后重试。',
  reset_required: '会话数据已变化，正在重新同步。',
  user_not_found: '未找到该用户。',
  invalid_response: '服务返回了非预期响应。',
  session_unavailable: '会话尚未开始。',
};

export function errorText(error: unknown, overrides?: Record<string, string>): string {
  if (error instanceof ChatApiError) {
    if (overrides?.[error.code]) return overrides[error.code];
    if (MESSAGES[error.code]) return MESSAGES[error.code];
    if (error.status === 0) return error.message || '操作失败，请重试。';
    if (error.status >= 500) return '服务暂时不可用，请稍后重试。';
    return '操作失败，请重试。';
  }
  if (error instanceof Error && error.message) return error.message;
  return '操作失败，请重试。';
}

export function codeText(code: string | undefined, fallback: string | undefined): string {
  if (code && MESSAGES[code]) return MESSAGES[code];
  return code ? '操作失败，请重试。' : (fallback || '操作失败，请重试。');
}

export function timeText(value: string): string {
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return '';
  return new Intl.DateTimeFormat('zh-CN', { hour: '2-digit', minute: '2-digit', hour12: false }).format(date);
}

export function dateText(value: string): string {
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return '';
  return new Intl.DateTimeFormat('zh-CN', { year: 'numeric', month: '2-digit', day: '2-digit' }).format(date);
}

export function previewText(summary: RoomSummary): string {
  const message = summary.last_message;
  if (!message) return '还没有消息';
  if (message.recalled_at) return '消息已撤回';
  return messagePreviewForContent(message.content_type, message.content, false);
}

export function isMuted(mutedUntil: string | null): boolean {
  return Boolean(mutedUntil && Date.parse(mutedUntil) > Date.now());
}

export function displayName(profile: Pick<UserProfile, 'display_name' | 'username'> | null | undefined): string {
  if (!profile) return '加载中…';
  return profile.display_name || profile.username;
}

export function initials(profile: Pick<UserProfile, 'display_name' | 'username'> | null | undefined): string {
  const name = profile?.display_name || profile?.username || '?';
  return name.slice(0, 1).toUpperCase();
}

export function messageItemKey(message: MessageView): string {
  return `message:${message.id}`;
}
