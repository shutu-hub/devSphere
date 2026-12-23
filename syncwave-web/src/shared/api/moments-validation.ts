import type {
  CommentPage,
  CommentThreadPage,
  CommentThreadView,
  CommentView,
  CoverView,
  MomentsFeedPage,
  MomentGrantResponse,
  MomentLikePreviewView,
  MomentLikeView,
  MomentLikesPage,
  MomentMediaView,
  MomentView,
  PrivacyView,
  UserMomentsPage,
} from './moments-types.ts';
import { isOpaqueId, isSnowflakeId } from '../lib/snowflake-id.ts';

export const MOMENT_CONTENT_MAX = 2000;
export const MOMENT_MEDIA_MAX = 9;
export const MOMENT_TARGETS_MIN = 1;
export const MOMENT_TARGETS_MAX = 1000;
export const MOMENT_COMMENT_MAX = 500;
export const MOMENT_FEED_LIMIT_DEFAULT = 20;
export const MOMENT_FEED_LIMIT_MAX = 50;
export const MOMENT_COMMENTS_LIMIT_DEFAULT = 20;
export const MOMENT_COMMENTS_LIMIT_MAX = 50;
export const MOMENT_LIKES_LIMIT_DEFAULT = 50;
export const MOMENT_LIKES_LIMIT_MAX = 100;
export const MOMENT_CURSOR_MAX_LENGTH = 4096;
export const MOMENT_CURSOR_PREFIX = 'm1.';
const MOMENT_CURSOR = /^m1\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+$/;

const VISIBILITIES = ['friends', 'private', 'selected', 'excluded'] as const;
const MEDIA_KINDS = ['image', 'video'] as const;

const ERROR_MESSAGES: Record<string, string> = {
  invalid_request: '请求无效，请检查输入。',
  invalid_json: '请求格式不正确。',
  payload_too_large: '输入内容过长。',
  unsupported_media_type: '请求格式不受支持。',
  invalid_cursor: '内容已变化，请刷新后重试。',
  invalid_audience: '所选可见范围无效，请重新选择好友。',
  unauthorized: '会话已过期，请重新登录。',
  forbidden: '没有权限执行此操作。',
  friendship_required: '你们当前不是好友。',
  moment_not_found: '动态不存在或已不可见。',
  comment_not_found: '评论不存在或已删除。',
  profile_not_found: '无法查看该用户的朋友圈。',
  moment_conflict: '该发布标识已用于不同内容，请重新编辑后再发布。',
  moment_deleted: '该发布标识对应的动态已删除，请重新编辑后再发布。',
  file_unavailable: '文件不可用，请重新选择或上传。',
  dependency_unavailable: '服务暂时不可用，请稍后重试。',
  network_error: '无法连接服务，请检查网络或后端。',
  timeout: '请求超时。',
  cancelled: '请求已取消。',
  invalid_response: '服务返回了非预期响应。',
  invalid_moment_id: '动态标识无效。',
  invalid_comment_id: '评论标识无效。',
  invalid_user_id: '用户标识无效。',
  invalid_file_id: '文件标识无效。',
};

export const MOMENTS_ERROR_CODES = Object.freeze(Object.keys(ERROR_MESSAGES));

export function momentsErrorMessage(code: string, fallback?: string): string {
  if (Object.hasOwn(ERROR_MESSAGES, code)) return ERROR_MESSAGES[code]!;
  if (typeof fallback === 'string' && fallback.length > 0 && fallback.length <= 500) return fallback;
  return '操作失败，请重试。';
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return Boolean(value && typeof value === 'object' && !Array.isArray(value));
}

function exactKeys(value: Record<string, unknown>, required: readonly string[], optional: readonly string[] = []): boolean {
  const keys = Object.keys(value);
  return keys.every(key => required.includes(key) || optional.includes(key)) &&
    required.every(key => Object.hasOwn(value, key));
}

function isNonNegativeSafeInteger(value: unknown): value is number {
  return typeof value === 'number' && Number.isSafeInteger(value) && value >= 0;
}

function isTimestamp(value: unknown): value is string {
  return typeof value === 'string' && value.length > 0 && value.length <= 64 &&
    /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d{1,9})?(Z|[+-]\d{2}:\d{2})$/.test(value) &&
    Number.isFinite(Date.parse(value));
}

export function charLength(value: string): number {
  return Array.from(value).length;
}

export function isMomentVisibility(value: unknown): value is MomentView['visibility'] {
  return typeof value === 'string' && (VISIBILITIES as readonly string[]).includes(value);
}

export function isMomentMediaKind(value: unknown): value is MomentMediaView['kind'] {
  return typeof value === 'string' && (MEDIA_KINDS as readonly string[]).includes(value);
}

export function isMomentsCursor(value: unknown): value is string {
  return typeof value === 'string' && value.length > MOMENT_CURSOR_PREFIX.length &&
    value.length <= MOMENT_CURSOR_MAX_LENGTH && MOMENT_CURSOR.test(value);
}

export function isMomentId(value: unknown): value is string {
  return isSnowflakeId(value);
}

export function isMomentMediaView(value: unknown): value is MomentMediaView {
  if (!isRecord(value) || !exactKeys(value, ['file_id', 'kind', 'position'])) return false;
  return isSnowflakeId(value.file_id) && isMomentMediaKind(value.kind) &&
    isNonNegativeSafeInteger(value.position) && value.position <= 8;
}

export function isMomentLikePreviewView(value: unknown): value is MomentLikePreviewView {
  if (!isRecord(value) || !exactKeys(value, ['user_id', 'created_at'])) return false;
  return isSnowflakeId(value.user_id) && isTimestamp(value.created_at);
}

export function isCommentView(value: unknown): value is CommentView {
  if (!isRecord(value) || !exactKeys(value, [
    'id', 'moment_id', 'author_id', 'content', 'root_comment_id',
    'reply_to_comment_id', 'reply_to_user_id', 'created_at',
  ])) return false;
  return isSnowflakeId(value.id) && isSnowflakeId(value.moment_id) && isSnowflakeId(value.author_id) &&
    typeof value.content === 'string' && charLength(value.content) >= 1 && charLength(value.content) <= MOMENT_COMMENT_MAX &&
    (value.root_comment_id === null || isSnowflakeId(value.root_comment_id)) &&
    (value.reply_to_comment_id === null || isSnowflakeId(value.reply_to_comment_id)) &&
    (value.reply_to_user_id === null || isSnowflakeId(value.reply_to_user_id)) &&
    isTimestamp(value.created_at);
}

export function isMomentView(value: unknown): value is MomentView {
  if (!isRecord(value) || !exactKeys(value, [
    'id', 'author_id', 'content', 'visibility', 'media', 'like_count', 'comment_count',
    'viewer_liked', 'likes_preview', 'comments_preview', 'created_at', 'updated_at',
  ])) return false;
  return isSnowflakeId(value.id) && isSnowflakeId(value.author_id) &&
    typeof value.content === 'string' && charLength(value.content) <= MOMENT_CONTENT_MAX &&
    isMomentVisibility(value.visibility) &&
    Array.isArray(value.media) && value.media.length <= MOMENT_MEDIA_MAX && value.media.every(isMomentMediaView) &&
    isNonNegativeSafeInteger(value.like_count) && isNonNegativeSafeInteger(value.comment_count) &&
    typeof value.viewer_liked === 'boolean' &&
    Array.isArray(value.likes_preview) && value.likes_preview.length <= 10 &&
    value.likes_preview.every(isMomentLikePreviewView) &&
    Array.isArray(value.comments_preview) && value.comments_preview.length <= 5 &&
    value.comments_preview.every(isCommentView) &&
    isTimestamp(value.created_at) && isTimestamp(value.updated_at);
}

function hasPageTail(value: Record<string, unknown>): boolean {
  if (typeof value.has_more !== 'boolean') return false;
  if (value.next_cursor === null) return value.has_more === false;
  return isMomentsCursor(value.next_cursor);
}

export function isMomentsFeedPage(value: unknown): value is MomentsFeedPage {
  if (!isRecord(value) || !exactKeys(value, ['viewer_cover_file_id', 'items', 'next_cursor', 'has_more'])) return false;
  return (value.viewer_cover_file_id === null || isSnowflakeId(value.viewer_cover_file_id)) &&
    Array.isArray(value.items) && value.items.every(isMomentView) && hasPageTail(value);
}

export function isUserMomentsPage(value: unknown): value is UserMomentsPage {
  if (!isRecord(value) || !exactKeys(value, ['user_id', 'cover_file_id', 'items', 'next_cursor', 'has_more'])) return false;
  return isSnowflakeId(value.user_id) &&
    (value.cover_file_id === null || isSnowflakeId(value.cover_file_id)) &&
    Array.isArray(value.items) && value.items.every(isMomentView) && hasPageTail(value);
}

export function isMomentLikeView(value: unknown): value is MomentLikeView {
  if (!isRecord(value) || !exactKeys(value, ['moment_id', 'liked', 'like_count'])) return false;
  return isSnowflakeId(value.moment_id) && typeof value.liked === 'boolean' &&
    isNonNegativeSafeInteger(value.like_count);
}

export function isMomentLikesPage(value: unknown): value is MomentLikesPage {
  if (!isRecord(value) || !exactKeys(value, ['items', 'next_cursor', 'has_more'])) return false;
  return Array.isArray(value.items) && value.items.every(isMomentLikePreviewView) && hasPageTail(value);
}

export function isCommentThreadView(value: unknown): value is CommentThreadView {
  if (!isRecord(value) || !exactKeys(value, ['comment', 'reply_count', 'latest_replies'])) return false;
  return isCommentView(value.comment) && isNonNegativeSafeInteger(value.reply_count) &&
    Array.isArray(value.latest_replies) && value.latest_replies.length <= 2 &&
    value.latest_replies.every(isCommentView);
}

export function isCommentThreadPage(value: unknown): value is CommentThreadPage {
  if (!isRecord(value) || !exactKeys(value, ['items', 'next_cursor', 'has_more'])) return false;
  return Array.isArray(value.items) && value.items.every(isCommentThreadView) && hasPageTail(value);
}

export function isCommentPage(value: unknown): value is CommentPage {
  if (!isRecord(value) || !exactKeys(value, ['items', 'next_cursor', 'has_more'])) return false;
  return Array.isArray(value.items) && value.items.every(isCommentView) && hasPageTail(value);
}

export function isPrivacyView(value: unknown): value is PrivacyView {
  if (!isRecord(value) || !exactKeys(value, ['target_user_id', 'hide_their_moments', 'hide_my_moments'])) return false;
  return isSnowflakeId(value.target_user_id) &&
    typeof value.hide_their_moments === 'boolean' && typeof value.hide_my_moments === 'boolean';
}

export function isCoverView(value: unknown): value is CoverView {
  return isRecord(value) && exactKeys(value, ['file_id']) && isSnowflakeId(value.file_id);
}

export function isMomentGrantResponse(value: unknown): value is MomentGrantResponse {
  if (!isRecord(value) || !exactKeys(value, ['grants']) || !Array.isArray(value.grants)) return false;
  if (value.grants.length > 50) return false;
  const seen = new Set<string>();
  return value.grants.every(item => {
    if (!isRecord(item) || !exactKeys(item, ['file_id', 'grant', 'expires_at'])) return false;
    if (!isSnowflakeId(item.file_id) || seen.has(item.file_id)) return false;
    seen.add(item.file_id);
    return typeof item.grant === 'string' &&
      item.grant.length > 4 && item.grant.length <= 8192 && item.grant.startsWith('v1.') &&
      /^[A-Za-z0-9._-]+$/.test(item.grant) && isTimestamp(item.expires_at);
  });
}

export type CreateMomentValidation =
  | { ok: true }
  | { ok: false; message: string };

export function validateCreateMomentInput(value: unknown): CreateMomentValidation {
  if (!isRecord(value)) return { ok: false, message: '发布内容无效。' };
  if (!exactKeys(value, ['client_moment_id', 'content', 'media', 'visibility'], ['target_user_ids'])) {
    return { ok: false, message: '发布内容包含无效字段。' };
  }
  if (!isOpaqueId(value.client_moment_id)) return { ok: false, message: '发布标识无效。' };
  if (typeof value.content !== 'string' || charLength(value.content) > MOMENT_CONTENT_MAX) {
    return { ok: false, message: '文字不能超过 2000 个字符。' };
  }
  if (!Array.isArray(value.media) || value.media.length > MOMENT_MEDIA_MAX) {
    return { ok: false, message: '最多只能添加 9 张图片或 1 个视频。' };
  }
  let images = 0;
  let videos = 0;
  const seen = new Set<string>();
  for (const item of value.media) {
    if (!isRecord(item) || !exactKeys(item, ['file_id', 'kind'])) {
      return { ok: false, message: '媒体内容无效。' };
    }
    if (!isSnowflakeId(item.file_id)) return { ok: false, message: '媒体文件标识无效。' };
    if (seen.has(item.file_id)) return { ok: false, message: '不能重复添加同一媒体。' };
    seen.add(item.file_id);
    if (item.kind === 'image') images += 1;
    else if (item.kind === 'video') videos += 1;
    else return { ok: false, message: '媒体类型无效。' };
  }
  if (videos > 1 || (videos === 1 && images > 0)) {
    return { ok: false, message: '图片和视频不能混合发布，视频只能添加 1 个。' };
  }
  if (!isMomentVisibility(value.visibility)) return { ok: false, message: '可见范围无效。' };
  const targets = value.target_user_ids;
  if (value.visibility === 'selected' || value.visibility === 'excluded') {
    if (!Array.isArray(targets) || targets.length < MOMENT_TARGETS_MIN || targets.length > MOMENT_TARGETS_MAX) {
      return { ok: false, message: '请选择 1 到 1000 位好友。' };
    }
    const targetSeen = new Set<string>();
    for (const target of targets) {
      if (!isSnowflakeId(target) || targetSeen.has(target)) {
        return { ok: false, message: '所选好友无效。' };
      }
      targetSeen.add(target);
    }
  } else if (targets !== undefined && (!Array.isArray(targets) || targets.length > 0)) {
    return { ok: false, message: '当前可见范围不需要选择好友。' };
  }
  if (value.content.length === 0 && value.media.length === 0) {
    return { ok: false, message: '请填写文字或添加图片、视频。' };
  }
  return { ok: true };
}

export function validateCommentsInput(value: unknown): { ok: true; content: string; replyTo?: string } | { ok: false; message: string } {
  if (!isRecord(value) || !exactKeys(value, ['content'], ['reply_to_comment_id'])) {
    return { ok: false, message: '评论内容无效。' };
  }
  if (typeof value.content !== 'string' || charLength(value.content) < 1 || charLength(value.content) > MOMENT_COMMENT_MAX) {
    return { ok: false, message: '评论需为 1 到 500 个字符。' };
  }
  if (value.reply_to_comment_id !== undefined && !isSnowflakeId(value.reply_to_comment_id)) {
    return { ok: false, message: '回复目标无效。' };
  }
  return {
    ok: true,
    content: value.content,
    ...(value.reply_to_comment_id !== undefined ? { replyTo: value.reply_to_comment_id } : {}),
  };
}

export function validateMomentLimit(value: number, min: number, max: number): boolean {
  return Number.isSafeInteger(value) && value >= min && value <= max;
}

export function isMomentFileGrantResponse(value: unknown): value is MomentGrantResponse {
  return isMomentGrantResponse(value);
}
