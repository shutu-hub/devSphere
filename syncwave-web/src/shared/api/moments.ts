import { desktop, type ChatError, type ChatRequestInput } from './desktop';
import type {
  CommentPage,
  CommentThreadPage,
  CommentView,
  CoverView,
  CreateMomentInput,
  MomentsFeedPage,
  MomentLikeView,
  MomentLikesPage,
  MomentView,
  PrivacyView,
  UserMomentsPage,
} from './moments-types';
import {
  isCommentPage,
  isCommentThreadPage,
  isCommentView,
  isCoverView,
  isMomentLikeView,
  isMomentLikesPage,
  isMomentView,
  isMomentsCursor,
  isMomentsFeedPage,
  isPrivacyView,
  isUserMomentsPage,
  MOMENT_COMMENTS_LIMIT_DEFAULT,
  MOMENT_COMMENTS_LIMIT_MAX,
  MOMENT_FEED_LIMIT_DEFAULT,
  MOMENT_FEED_LIMIT_MAX,
  MOMENT_LIKES_LIMIT_DEFAULT,
  MOMENT_LIKES_LIMIT_MAX,
  momentsErrorMessage,
  validateCommentsInput,
  validateCreateMomentInput,
  validateMomentLimit,
} from './moments-validation';
import { isSnowflakeId } from '../lib/snowflake-id';

export class MomentsApiError extends Error {
  readonly code: string;
  readonly status: number;
  readonly requestId?: string;
  readonly retryable?: boolean;

  constructor(error: ChatError) {
    super(momentsErrorMessage(error.code, error.message));
    this.name = 'MomentsApiError';
    this.code = error.code;
    this.status = error.status;
    this.requestId = error.request_id;
    this.retryable = error.retryable;
  }
}

function requireId(value: string, label: string): void {
  if (!isSnowflakeId(value)) {
    throw new MomentsApiError({ code: 'invalid_request', message: `${label}无效。`, status: 400 });
  }
}

function validateLimit(limit: number, max: number): void {
  if (!validateMomentLimit(limit, 1, max)) {
    throw new MomentsApiError({ code: 'invalid_request', message: '分页数量无效。', status: 400 });
  }
}

function validateCursor(cursor: string | undefined): void {
  if (cursor !== undefined && !isMomentsCursor(cursor)) {
    throw new MomentsApiError({ code: 'invalid_cursor', message: '分页游标无效。', status: 400 });
  }
}

async function request<T>(
  input: ChatRequestInput,
  valid: (value: unknown) => value is T,
): Promise<T> {
  const result = await desktop().chat.request(input);
  if (!result.ok) throw new MomentsApiError(result.error);
  if (!valid(result.data)) {
    throw new MomentsApiError({ code: 'invalid_response', message: '服务返回了非预期响应。', status: 0 });
  }
  return result.data;
}

function isNull(value: unknown): value is null {
  return value === null;
}

function pageQuery(cursor: string | undefined, limit: number): Record<string, string> {
  const query: Record<string, string> = { limit: String(limit) };
  if (cursor !== undefined) query.cursor = cursor;
  return query;
}

export function getMomentsFeed(options: { cursor?: string; limit?: number } = {}): Promise<MomentsFeedPage> {
  const limit = options.limit ?? MOMENT_FEED_LIMIT_DEFAULT;
  validateLimit(limit, MOMENT_FEED_LIMIT_MAX);
  validateCursor(options.cursor);
  return request({
    method: 'GET',
    path: '/v1/moments/feed',
    query: pageQuery(options.cursor, limit),
  }, isMomentsFeedPage);
}

export function createMoment(input: CreateMomentInput): Promise<MomentView> {
  const validation = validateCreateMomentInput(input);
  if (!validation.ok) {
    throw new MomentsApiError({ code: 'invalid_request', message: validation.message, status: 400 });
  }
  const body = {
    client_moment_id: input.client_moment_id,
    content: input.content,
    media: input.media.map(item => ({ file_id: item.file_id, kind: item.kind })),
    visibility: input.visibility,
    ...(input.target_user_ids !== undefined ? { target_user_ids: input.target_user_ids } : {}),
  };
  return request({ method: 'POST', path: '/v1/moments', body }, isMomentView);
}

export function getMoment(momentId: string): Promise<MomentView> {
  requireId(momentId, '动态标识');
  return request({ method: 'GET', path: `/v1/moments/${momentId}` }, isMomentView);
}

export function deleteMoment(momentId: string): Promise<null> {
  requireId(momentId, '动态标识');
  return request({ method: 'DELETE', path: `/v1/moments/${momentId}` }, isNull);
}

export function likeMoment(momentId: string): Promise<MomentLikeView> {
  requireId(momentId, '动态标识');
  return request({ method: 'PUT', path: `/v1/moments/${momentId}/like` }, isMomentLikeView);
}

export function unlikeMoment(momentId: string): Promise<MomentLikeView> {
  requireId(momentId, '动态标识');
  return request({ method: 'DELETE', path: `/v1/moments/${momentId}/like` }, isMomentLikeView);
}

export function listMomentLikes(
  momentId: string,
  options: { cursor?: string; limit?: number } = {},
): Promise<MomentLikesPage> {
  requireId(momentId, '动态标识');
  const limit = options.limit ?? MOMENT_LIKES_LIMIT_DEFAULT;
  validateLimit(limit, MOMENT_LIKES_LIMIT_MAX);
  validateCursor(options.cursor);
  return request({
    method: 'GET',
    path: `/v1/moments/${momentId}/likes`,
    query: pageQuery(options.cursor, limit),
  }, isMomentLikesPage);
}

export function addMomentComment(
  momentId: string,
  content: string,
  replyToCommentId?: string,
): Promise<CommentView> {
  requireId(momentId, '动态标识');
  const validation = validateCommentsInput({
    content,
    ...(replyToCommentId !== undefined ? { reply_to_comment_id: replyToCommentId } : {}),
  });
  if (!validation.ok) {
    throw new MomentsApiError({ code: 'invalid_request', message: validation.message, status: 400 });
  }
  if (validation.replyTo !== undefined) requireId(validation.replyTo, '评论标识');
  return request({
    method: 'POST',
    path: `/v1/moments/${momentId}/comments`,
    body: {
      content: validation.content,
      ...(validation.replyTo !== undefined ? { reply_to_comment_id: validation.replyTo } : {}),
    },
  }, isCommentView);
}

export function listMomentComments(
  momentId: string,
  options: { cursor?: string; limit?: number } = {},
): Promise<CommentThreadPage> {
  requireId(momentId, '动态标识');
  const limit = options.limit ?? MOMENT_COMMENTS_LIMIT_DEFAULT;
  validateLimit(limit, MOMENT_COMMENTS_LIMIT_MAX);
  validateCursor(options.cursor);
  return request({
    method: 'GET',
    path: `/v1/moments/${momentId}/comments`,
    query: pageQuery(options.cursor, limit),
  }, isCommentThreadPage);
}

export function listCommentReplies(
  momentId: string,
  rootCommentId: string,
  options: { cursor?: string; limit?: number } = {},
): Promise<CommentPage> {
  requireId(momentId, '动态标识');
  requireId(rootCommentId, '评论标识');
  const limit = options.limit ?? MOMENT_LIKES_LIMIT_DEFAULT;
  validateLimit(limit, MOMENT_LIKES_LIMIT_MAX);
  validateCursor(options.cursor);
  return request({
    method: 'GET',
    path: `/v1/moments/${momentId}/comments/${rootCommentId}/replies`,
    query: pageQuery(options.cursor, limit),
  }, isCommentPage);
}

export function deleteMomentComment(momentId: string, commentId: string): Promise<null> {
  requireId(momentId, '动态标识');
  requireId(commentId, '评论标识');
  return request({
    method: 'DELETE',
    path: `/v1/moments/${momentId}/comments/${commentId}`,
  }, isNull);
}

export function getMomentsPrivacy(targetUserId: string): Promise<PrivacyView> {
  requireId(targetUserId, '用户标识');
  return request({
    method: 'GET',
    path: `/v1/moments/privacy/${targetUserId}`,
  }, isPrivacyView);
}

export function setMomentsPrivacy(
  targetUserId: string,
  input: { hide_their_moments: boolean; hide_my_moments: boolean },
): Promise<PrivacyView> {
  requireId(targetUserId, '用户标识');
  if (typeof input.hide_their_moments !== 'boolean' || typeof input.hide_my_moments !== 'boolean') {
    throw new MomentsApiError({ code: 'invalid_request', message: '隐私设置无效。', status: 400 });
  }
  return request({
    method: 'PUT',
    path: `/v1/moments/privacy/${targetUserId}`,
    body: {
      hide_their_moments: input.hide_their_moments,
      hide_my_moments: input.hide_my_moments,
    },
  }, isPrivacyView);
}

export function getUserMoments(
  userId: string,
  options: { cursor?: string; limit?: number } = {},
): Promise<UserMomentsPage> {
  requireId(userId, '用户标识');
  const limit = options.limit ?? MOMENT_FEED_LIMIT_DEFAULT;
  validateLimit(limit, MOMENT_FEED_LIMIT_MAX);
  validateCursor(options.cursor);
  return request({
    method: 'GET',
    path: `/v1/moments/users/${userId}`,
    query: pageQuery(options.cursor, limit),
  }, isUserMomentsPage);
}

export function setMomentCover(fileId: string): Promise<CoverView> {
  requireId(fileId, '文件标识');
  return request({
    method: 'PUT',
    path: '/v1/moments/cover',
    body: { file_id: fileId },
  }, isCoverView);
}

export function clearMomentCover(): Promise<null> {
  return request({ method: 'DELETE', path: '/v1/moments/cover' }, isNull);
}
