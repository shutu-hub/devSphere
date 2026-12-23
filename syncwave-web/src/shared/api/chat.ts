import { desktop, type ChatError, type ChatRequestInput } from './desktop';
import type {
  AfterChangePage,
  ContactBatchRemarkResult,
  ContactRequestAcceptResult,
  ContactRequestActionResult,
  ContactRequestCreateResult,
  ContactRemarkResult,
  CreateRoomInput,
  MessageAcceptedAck,
  MessagePage,
  MessageSendStatus,
  MessagesBySeq,
  MessageView,
  ReadResponse,
  RoomDetail,
  RoomMemberPage,
  RoomMemberView,
  RoomPinView,
  StickerFavoriteResult,
  SyncResponse,
  UserProfile,
} from './chat-types';
import {
  isAfterChangePage,
  isContactBatchRemarkResult,
  isContactRemarkResult,
  isContactRequestAcceptResult,
  isContactRequestActionResult,
  isContactRequestCreateResult,
  isMessageAcceptedAck,
  isMessagePage,
  isMessageSendStatus,
  isMessagesBySeq,
  isMessageView,
  isReadResponse,
  isRoomDetail,
  isRoomMemberPage,
  isRoomMemberView,
  isRoomPinView,
  isStickerFavoriteResult,
  isSyncResponse,
  isUserProfile,
} from './chat-validation';
import { isSnowflakeId } from '../lib/snowflake-id';
import { isCallCursor, isCallView, type CallView } from '../realtime/protocol';

export class ChatApiError extends Error {
  readonly code: string;
  readonly status: number;
  readonly requestId?: string;
  readonly resetScope?: string;
  readonly retryable?: boolean;

  constructor(error: ChatError) {
    super(error.message);
    this.name = 'ChatApiError';
    this.code = error.code;
    this.status = error.status;
    this.requestId = error.request_id;
    this.resetScope = error.reset_scope;
    this.retryable = error.retryable;
  }
}

function requireEntityId(value: string, label: string): void {
  if (!isSnowflakeId(value)) {
    throw new ChatApiError({ code: 'invalid_request', message: `无效的${label}。`, status: 400 });
  }
}

async function request<T>(
  input: ChatRequestInput,
  valid: (value: unknown) => value is T,
): Promise<T> {
  const result = await desktop().chat.request(input);
  if (!result.ok) throw new ChatApiError(result.error);
  if (!valid(result.data)) {
    throw new ChatApiError({ code: 'invalid_response', message: '服务返回了非预期响应。', status: 0 });
  }
  return result.data;
}

function isNull(value: unknown): value is null {
  return value === null;
}

export type ActiveCallPage = { items: CallView[]; next_cursor: string | null };

export function getActiveCalls(cursor?: string): Promise<ActiveCallPage> {
  return request({ method: 'GET', path: '/v1/calls/active', query: cursor ? { limit: '100', cursor } : { limit: '100' } },
    (value): value is ActiveCallPage => {
      if (!value || typeof value !== 'object') return false;
      const page = value as Partial<ActiveCallPage>;
      return Array.isArray(page.items) && page.items.length <= 100 && page.items.every(isCallView) &&
        (page.next_cursor === null || isCallCursor(page.next_cursor));
    });
}

type CallReceipt = { call_id: string; version: number };

function isCallReceipt(value: unknown): value is CallReceipt {
  if (!value || typeof value !== 'object') return false;
  const receipt = value as Partial<CallReceipt>;
  return isSnowflakeId(receipt.call_id) && typeof receipt.version === 'number' && Number.isSafeInteger(receipt.version) && receipt.version > 0;
}

export function startCall(roomId: string, kind: CallView['media_kind'], commandId: string, inviteUserIds?: string[]): Promise<CallReceipt> {
  requireEntityId(roomId, '房间标识');
  const body = { command_id: commandId, media_kind: kind, invite_user_ids: inviteUserIds };
  return request({ method: 'POST', path: `/v1/rooms/${roomId}/calls`, body }, isCallReceipt);
}

export function getCall(callId: string): Promise<CallView> {
  requireEntityId(callId, '呼叫标识');
  return request({ method: 'GET', path: `/v1/calls/${callId}` }, isCallView);
}

export function callAction(callId: string, action: 'accept' | 'decline' | 'cancel' | 'leave', commandId: string): Promise<CallReceipt> {
  requireEntityId(callId, '呼叫标识');
  return request({ method: 'POST', path: `/v1/calls/${callId}/${action}`, body: { command_id: commandId } },
    (value): value is CallReceipt => isCallReceipt(value) && value.call_id === callId);
}

const callParticipantStates = ['invited', 'joining', 'joined'] as const;
type CallParticipant = { user_id: string; state: typeof callParticipantStates[number] };
export type CallParticipants = { can_manage: boolean; items: CallParticipant[] };

export function getCallParticipants(callId: string): Promise<CallParticipants> {
  requireEntityId(callId, '呼叫标识');
  return request({ method: 'GET', path: `/v1/calls/${callId}/participants` }, (value): value is CallParticipants => {
    if (!value || typeof value !== 'object') return false;
    const roster = value as Partial<CallParticipants>;
    return typeof roster.can_manage === 'boolean' && Array.isArray(roster.items) && roster.items.length <= 16 &&
      roster.items.every(item => item && isSnowflakeId(item.user_id) && callParticipantStates.includes(item.state)) &&
      new Set(roster.items.map(item => item.user_id)).size === roster.items.length;
  });
}

export function changeCallParticipants(callId: string, commandId: string, change: { inviteUserIds: string[] } | { userId: string }): Promise<CallReceipt> {
  requireEntityId(callId, '呼叫标识');
  const invite = 'inviteUserIds' in change;
  const body = invite ? { command_id: commandId, invite_user_ids: change.inviteUserIds } : { command_id: commandId, user_id: change.userId };
  return request({ method: 'POST', path: `/v1/calls/${callId}/${invite ? 'invite' : 'remove'}`, body },
    (value): value is CallReceipt => isCallReceipt(value) && value.call_id === callId);
}

export function lookupUserByUsername(username: string): Promise<UserProfile> {
  return request({ method: 'GET', path: `/v1/users/by-username/${encodeURIComponent(username)}` }, isUserProfile);
}

export function getUser(userId: string): Promise<UserProfile> {
  requireEntityId(userId, '用户标识');
  return request({ method: 'GET', path: `/v1/users/${userId}` }, isUserProfile);
}

export function createRoom(input: CreateRoomInput): Promise<RoomDetail> {
  for (const memberId of input.member_ids) requireEntityId(memberId, '成员标识');
  return request({ method: 'POST', path: '/v1/rooms', body: input }, isRoomDetail);
}

export function getRoom(roomId: string): Promise<RoomDetail> {
  requireEntityId(roomId, '会话标识');
  return request({ method: 'GET', path: `/v1/rooms/${roomId}` }, isRoomDetail);
}

export function listMembers(roomId: string, cursor?: string, limit = 50): Promise<RoomMemberPage> {
  requireEntityId(roomId, '会话标识');
  const query: Record<string, string> = { limit: String(limit) };
  if (cursor) query.cursor = cursor;
  return request({ method: 'GET', path: `/v1/rooms/${roomId}/members`, query }, isRoomMemberPage);
}

export function addMember(roomId: string, userId: string): Promise<RoomMemberView> {
  requireEntityId(roomId, '会话标识');
  requireEntityId(userId, '用户标识');
  return request({ method: 'POST', path: `/v1/rooms/${roomId}/members`, body: { user_id: userId } }, isRoomMemberView);
}

export function removeMember(roomId: string, userId: string, expectedEpoch: number): Promise<null> {
  requireEntityId(roomId, '会话标识');
  requireEntityId(userId, '用户标识');
  return request({
    method: 'DELETE',
    path: `/v1/rooms/${roomId}/members/${userId}`,
    query: { expected_epoch: String(expectedEpoch) },
  }, isNull);
}

export function muteMember(
  roomId: string,
  userId: string,
  expectedEpoch: number,
  mutedUntil: string | null,
): Promise<RoomMemberView> {
  requireEntityId(roomId, '会话标识');
  requireEntityId(userId, '用户标识');
  return request({
    method: 'PATCH',
    path: `/v1/rooms/${roomId}/members/${userId}`,
    body: { expected_epoch: expectedEpoch, muted_until: mutedUntil },
  }, isRoomMemberView);
}

export function setMemberRole(
  roomId: string,
  userId: string,
  role: 'admin' | 'member',
  expectedEpoch: number,
): Promise<RoomMemberView> {
  requireEntityId(roomId, '会话标识');
  requireEntityId(userId, '用户标识');
  return request({
    method: 'PATCH',
    path: `/v1/rooms/${roomId}/members/${userId}/role`,
    body: { expected_epoch: expectedEpoch, role },
  }, isRoomMemberView);
}

export function updateRoomProfile(
  roomId: string,
  input: { expectedProfileVersion: number; name?: string; announcement?: string; avatarFileId?: string | null },
): Promise<RoomDetail> {
  requireEntityId(roomId, '会话标识');
  if (input.avatarFileId !== undefined && input.avatarFileId !== null) {
    requireEntityId(input.avatarFileId, '文件标识');
  }
  return request({
    method: 'PATCH',
    path: `/v1/rooms/${roomId}`,
    body: {
      expected_profile_version: input.expectedProfileVersion,
      ...(input.name !== undefined ? { name: input.name } : {}),
      ...(input.announcement !== undefined ? { announcement: input.announcement } : {}),
      ...(input.avatarFileId !== undefined ? { avatar_file_id: input.avatarFileId } : {}),
    },
  }, isRoomDetail);
}

export function transferRoomOwnership(
  roomId: string,
  targetUserId: string,
  expectedAclVersion: number,
): Promise<RoomDetail> {
  requireEntityId(roomId, '会话标识');
  requireEntityId(targetUserId, '用户标识');
  return request({
    method: 'POST',
    path: `/v1/rooms/${roomId}/owner-transfer`,
    body: { target_user_id: targetUserId, expected_acl_version: expectedAclVersion },
  }, isRoomDetail);
}

export function setRoomMuteAll(roomId: string, muteAll: boolean, expectedAclVersion: number): Promise<RoomDetail> {
  requireEntityId(roomId, '会话标识');
  return request({
    method: 'PUT',
    path: `/v1/rooms/${roomId}/mute-all`,
    body: { mute_all: muteAll, expected_acl_version: expectedAclVersion },
  }, isRoomDetail);
}

export function disbandRoom(roomId: string, expectedAclVersion: number): Promise<null> {
  requireEntityId(roomId, '会话标识');
  return request({
    method: 'DELETE',
    path: `/v1/rooms/${roomId}`,
    query: { expected_acl_version: String(expectedAclVersion) },
  }, isNull);
}

export function listMessages(
  roomId: string,
  options: { beforeSeq?: number; afterSeq?: number; limit?: number } = {},
): Promise<MessagePage> {
  requireEntityId(roomId, '会话标识');
  const query: Record<string, string> = { limit: String(options.limit ?? 50) };
  if (options.beforeSeq !== undefined) query.before_seq = String(options.beforeSeq);
  if (options.afterSeq !== undefined) query.after_seq = String(options.afterSeq);
  return request({ method: 'GET', path: `/v1/rooms/${roomId}/messages`, query }, isMessagePage);
}

export function listAfterChange(roomId: string, afterChange: string, limit = 50): Promise<AfterChangePage> {
  requireEntityId(roomId, '会话标识');
  return request({
    method: 'GET',
    path: `/v1/rooms/${roomId}/messages`,
    query: { after_change: afterChange, limit: String(limit) },
  }, isAfterChangePage);
}

export function sendMessage(
  roomId: string,
  clientMsgId: string,
  contentType: 'text/plain' | 'image' | 'file' | 'sticker',
  content: string,
): Promise<MessageAcceptedAck> {
  requireEntityId(roomId, '会话标识');
  return request({
    method: 'POST',
    path: `/v1/rooms/${roomId}/messages`,
    body: { client_msg_id: clientMsgId, content_type: contentType, content },
  }, isMessageAcceptedAck);
}

export function getMessageSendStatus(roomId: string, clientMsgId: string): Promise<MessageSendStatus> {
  requireEntityId(roomId, '会话标识');
  return request({
    method: 'GET',
    path: '/v1/messages/send-status',
    query: { room_id: roomId, client_msg_id: clientMsgId },
  }, isMessageSendStatus);
}

export function getMessagesBySeq(roomId: string, seqs: number[]): Promise<MessagesBySeq> {
  requireEntityId(roomId, '会话标识');
  return request({ method: 'POST', path: '/v1/messages/by-seq', body: { room_id: roomId, seqs } }, isMessagesBySeq);
}

export function markRead(roomId: string, lastReadSeq: number): Promise<ReadResponse> {
  requireEntityId(roomId, '会话标识');
  return request({
    method: 'PUT',
    path: `/v1/conversations/${roomId}/read`,
    body: { target: 'sequence', last_read_seq: lastReadSeq },
  }, isReadResponse);
}

export function setRoomPin(roomId: string, pinned: boolean): Promise<RoomPinView> {
  requireEntityId(roomId, '会话标识');
  return request({
    method: 'PATCH',
    path: `/v1/conversations/${roomId}`,
    body: { pinned },
  }, isRoomPinView);
}

export function recallMessage(roomId: string, messageId: string): Promise<MessageView> {
  requireEntityId(roomId, '会话标识');
  requireEntityId(messageId, '消息标识');
  return request({ method: 'POST', path: `/v1/rooms/${roomId}/messages/${messageId}/recall` }, isMessageView);
}

export function sendContactRequest(targetId: string, message?: string): Promise<ContactRequestCreateResult> {
  requireEntityId(targetId, '用户标识');
  return request({
    method: 'POST',
    path: '/v1/contacts/requests',
    body: { target_id: targetId, ...(message !== undefined ? { message } : {}) },
  }, isContactRequestCreateResult);
}

export function acceptContactRequest(requestId: string): Promise<ContactRequestAcceptResult> {
  requireEntityId(requestId, '申请标识');
  return request({
    method: 'POST',
    path: `/v1/contacts/requests/${requestId}/accept`,
  }, isContactRequestAcceptResult);
}

export function rejectContactRequest(requestId: string): Promise<ContactRequestActionResult> {
  requireEntityId(requestId, '申请标识');
  return request({
    method: 'POST',
    path: `/v1/contacts/requests/${requestId}/reject`,
  }, isContactRequestActionResult);
}

export function cancelContactRequest(requestId: string): Promise<ContactRequestActionResult> {
  requireEntityId(requestId, '申请标识');
  return request({
    method: 'POST',
    path: `/v1/contacts/requests/${requestId}/cancel`,
  }, isContactRequestActionResult);
}

export function setContactRemark(userId: string, remark: string): Promise<ContactRemarkResult> {
  requireEntityId(userId, '用户标识');
  return request({
    method: 'PATCH',
    path: `/v1/contacts/${userId}`,
    body: { remark },
  }, isContactRemarkResult);
}

export function setContactRemarks(userIds: string[], remark: string): Promise<ContactBatchRemarkResult> {
  if (userIds.length < 1 || userIds.length > 100 || new Set(userIds).size !== userIds.length) {
    throw new ChatApiError({ code: 'invalid_request', message: '无效的批量备注请求。', status: 400 });
  }
  for (const userId of userIds) requireEntityId(userId, '用户标识');
  return request({
    method: 'PATCH',
    path: '/v1/contacts',
    body: { user_ids: userIds, remark },
  }, isContactBatchRemarkResult).then(result => {
    if (result.results.length !== userIds.length ||
        result.results.some((row, index) => row.user_id !== userIds[index])) {
      throw new ChatApiError({ code: 'invalid_response', message: '服务返回了非预期响应。', status: 0 });
    }
    return result;
  });
}

export function removeContact(userId: string): Promise<null> {
  requireEntityId(userId, '用户标识');
  return request({ method: 'DELETE', path: `/v1/contacts/${userId}` }, isNull);
}

export function blockContact(userId: string): Promise<null> {
  requireEntityId(userId, '用户标识');
  return request({ method: 'PUT', path: `/v1/contacts/blocks/${userId}` }, isNull);
}

export function unblockContact(userId: string): Promise<null> {
  requireEntityId(userId, '用户标识');
  return request({ method: 'DELETE', path: `/v1/contacts/blocks/${userId}` }, isNull);
}

export function getSync(since?: string, limit = 50): Promise<SyncResponse> {
  const query: Record<string, string> = { limit: String(limit) };
  if (since) query.since = since;
  return request({ method: 'GET', path: '/v1/sync', query }, isSyncResponse);
}

export function addStickerFavorite(
  fileId: string,
  sourceMessageId?: string,
): Promise<StickerFavoriteResult> {
  requireEntityId(fileId, '文件标识');
  if (sourceMessageId !== undefined) requireEntityId(sourceMessageId, '消息标识');
  return request({
    method: 'POST',
    path: '/v1/stickers/favorites',
    body: {
      file_id: fileId,
      ...(sourceMessageId !== undefined ? { source_message_id: sourceMessageId } : {}),
    },
  }, isStickerFavoriteResult);
}

export function removeStickerFavorite(fileId: string): Promise<null> {
  requireEntityId(fileId, '文件标识');
  return request({ method: 'DELETE', path: `/v1/stickers/favorites/${fileId}` }, isNull);
}
