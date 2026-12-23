import type {
  AfterChangePage,
  ContactBatchRemarkResult,
  ContactRemarkResult,
  ContactRequestAcceptResult,
  ContactRequestActionResult,
  ContactRequestCreateResult,
  ContactView,
  FriendRequestView,
  MembershipView,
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
  RoomSummary,
  StickerFavoriteResult,
  StickerFavoriteView,
  SyncControlEvent,
  SyncFriendRequestView,
  SyncResponse,
  UserBlockView,
  UserProfile,
} from './chat-types.ts';
import { isOpaqueId, isSnowflakeId } from '../lib/snowflake-id.ts';

// Final sync v5 opaque token codec (sync and room after_change share it).
// The client never parses payloads; it only accepts the current v5 token prefix.
export const SYNC_TOKEN_VERSION = 'v5';
const TOKEN_PREFIX = `${SYNC_TOKEN_VERSION}.`;
export const SYNC_TOKEN_MAX_LENGTH = 8192;

export function isV5Token(value: unknown): value is string {
  return typeof value === 'string' && value.length > TOKEN_PREFIX.length &&
    value.length <= SYNC_TOKEN_MAX_LENGTH && value.startsWith(TOKEN_PREFIX);
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return Boolean(value && typeof value === 'object' && !Array.isArray(value));
}

function isSafeInteger(value: unknown): value is number {
  return typeof value === 'number' && Number.isSafeInteger(value);
}

function isPositiveSafeInteger(value: unknown): value is number {
  return isSafeInteger(value) && value > 0;
}

function isNonNegativeSafeInteger(value: unknown): value is number {
  return isSafeInteger(value) && value >= 0;
}

function isNullableString(value: unknown): value is string | null {
  return value === null || typeof value === 'string';
}

const FRIEND_REQUEST_STATUSES = ['pending', 'accepted', 'rejected', 'cancelled'] as const;
const ROOM_STATUSES = ['active', 'disbanded'] as const;

export function isMessageView(value: unknown): value is MessageView {
  if (!isRecord(value)) return false;
  return isSnowflakeId(value.id) && isSnowflakeId(value.room_id) &&
    isPositiveSafeInteger(value.room_seq) && isSnowflakeId(value.sender_id) &&
    isOpaqueId(value.client_msg_id) &&
    typeof value.content_type === 'string' && typeof value.content === 'string' &&
    isPositiveSafeInteger(value.version) &&
    isNullableString(value.recalled_at) &&
    (value.recalled_by === null || isSnowflakeId(value.recalled_by)) &&
    typeof value.created_at === 'string' && typeof value.updated_at === 'string';
}

export function isMembershipView(value: unknown): value is MembershipView {
  if (!isRecord(value)) return false;
  return isSafeInteger(value.membership_epoch) && typeof value.role === 'string' &&
    isSafeInteger(value.join_seq) && isSafeInteger(value.last_read_seq) &&
    isNullableString(value.muted_until) && typeof value.pinned === 'boolean' &&
    isPositiveSafeInteger(value.preferences_version);
}

export function isRoomSummary(value: unknown): value is RoomSummary {
  if (!isRecord(value)) return false;
  return isSnowflakeId(value.id) && typeof value.type === 'string' &&
    isNullableString(value.name) && isSnowflakeId(value.created_by) &&
    isSafeInteger(value.last_seq) && isSafeInteger(value.last_change_seq) &&
    isSafeInteger(value.acl_version) &&
    (ROOM_STATUSES as readonly string[]).includes(value.status as string) &&
    typeof value.mute_all === 'boolean' &&
    isPositiveSafeInteger(value.profile_version) &&
    (value.avatar_file_id === null || isSnowflakeId(value.avatar_file_id)) &&
    typeof value.last_activity_at === 'string' &&
    typeof value.created_at === 'string' && isMembershipView(value.membership) &&
    typeof value.has_unread === 'boolean' &&
    (value.last_message === null || isMessageView(value.last_message));
}

export function isRoomDetail(value: unknown): value is RoomDetail {
  if (!isRecord(value)) return false;
  const record = value as Record<string, unknown>;
  return isRoomSummary(value) &&
    typeof record.announcement === 'string' && record.announcement.length <= 500 &&
    isNonNegativeSafeInteger(record.member_count);
}

export function isRoomMemberView(value: unknown): value is RoomMemberView {
  if (!isRecord(value)) return false;
  return isSnowflakeId(value.user_id) && typeof value.role === 'string' &&
    isSafeInteger(value.membership_epoch) && isSafeInteger(value.join_seq) &&
    isNullableString(value.muted_until) && typeof value.joined_at === 'string';
}

export function isRoomMemberPage(value: unknown): value is RoomMemberPage {
  if (!isRecord(value)) return false;
  return Array.isArray(value.items) && value.items.every(isRoomMemberView) &&
    typeof value.has_more === 'boolean' && isNullableString(value.next_cursor) &&
    isPositiveSafeInteger(value.acl_version);
}

export function isUserProfile(value: unknown): value is UserProfile {
  if (!isRecord(value)) return false;
  return isSnowflakeId(value.id) && typeof value.username === 'string' &&
    typeof value.display_name === 'string' && typeof value.bio === 'string' &&
    isNullableString(value.avatar_url) &&
    typeof value.created_at === 'string' && typeof value.updated_at === 'string';
}

export function isMessagePage(value: unknown): value is MessagePage {
  if (!isRecord(value)) return false;
  return Array.isArray(value.items) && value.items.every(isMessageView) &&
    typeof value.has_more === 'boolean' &&
    (value.next_before_seq === null || isSafeInteger(value.next_before_seq)) &&
    (value.next_after_seq === null || isSafeInteger(value.next_after_seq)) &&
    isV5Token(value.change_token);
}

export function isAfterChangePage(value: unknown): value is AfterChangePage {
  if (!isRecord(value)) return false;
  return Array.isArray(value.items) && value.items.every(isMessageView) &&
    typeof value.has_more === 'boolean' && isV5Token(value.next);
}

// Current message acceptance is exactly this queue-acceptance shape. Any extra
// field (including room_seq) is rejected rather than decoded as a persisted ACK.
export function isMessageAcceptedAck(value: unknown): value is MessageAcceptedAck {
  if (!isRecord(value)) return false;
  const keys = Object.keys(value);
  return keys.length === 4 &&
    keys.every(key => key === 'message_id' || key === 'room_id' || key === 'client_msg_id' || key === 'created_at') &&
    isSnowflakeId(value.message_id) && isSnowflakeId(value.room_id) &&
    isOpaqueId(value.client_msg_id) &&
    typeof value.created_at === 'string' && value.created_at.length > 0;
}

export function isMessageSendStatus(value: unknown): value is MessageSendStatus {
  if (!isRecord(value) || !isSnowflakeId(value.room_id) || !isOpaqueId(value.client_msg_id) ||
      typeof value.server_time !== 'string' || !Number.isFinite(Date.parse(value.server_time))) return false;
  const { state, message_id, room_seq, message_version, failure_code } = value;
  if (state === 'persisted') return isSnowflakeId(message_id) &&
    isPositiveSafeInteger(room_seq) && isPositiveSafeInteger(message_version) && failure_code === null;
  if (room_seq !== null || message_version !== null) return false;
  if (state === 'not_found') return message_id === null && failure_code === null;
  if (state === 'accepted') return isSnowflakeId(message_id) && failure_code === null;
  return state === 'failed' && isSnowflakeId(message_id) && isOpaqueId(failure_code);
}

export function isMessagesBySeq(value: unknown): value is MessagesBySeq {
  return isRecord(value) && Array.isArray(value.messages) && value.messages.length <= 20 &&
    value.messages.every(isMessageView) && Array.isArray(value.omitted_seqs) && value.omitted_seqs.length <= 20 &&
    value.omitted_seqs.every(isPositiveSafeInteger);
}

export function isReadResponse(value: unknown): value is ReadResponse {
  if (!isRecord(value)) return false;
  return isSnowflakeId(value.room_id) && isSafeInteger(value.last_read_seq);
}

export function isRoomPinView(value: unknown): value is RoomPinView {
  if (!isRecord(value)) return false;
  return isSnowflakeId(value.room_id) && isSafeInteger(value.membership_epoch) &&
    typeof value.pinned === 'boolean' && isPositiveSafeInteger(value.preferences_version);
}

export function isSyncControlEvent(value: unknown): value is SyncControlEvent {
  if (!isRecord(value)) return false;
  return isSafeInteger(value.control_seq) && isSnowflakeId(value.room_id) &&
    typeof value.event_type === 'string' && isSafeInteger(value.membership_epoch) &&
    isSafeInteger(value.acl_version) && typeof value.occurred_at === 'string';
}

export function isContactView(value: unknown): value is ContactView {
  if (!isRecord(value)) return false;
  return isSnowflakeId(value.user_id) && isNullableString(value.remark) &&
    typeof value.created_at === 'string';
}

export function isFriendRequestView(value: unknown): value is FriendRequestView {
  if (!isRecord(value)) return false;
  if (!isSnowflakeId(value.id) || !isSnowflakeId(value.requester_id) ||
      !isSnowflakeId(value.target_id) || value.requester_id === value.target_id ||
      typeof value.message !== 'string' ||
      !(FRIEND_REQUEST_STATUSES as readonly string[]).includes(value.status as string) ||
      typeof value.created_at !== 'string') return false;
  if (value.status === 'pending') return value.resolved_at === null;
  return typeof value.resolved_at === 'string' && value.resolved_at.length > 0;
}

export function isSyncFriendRequestView(value: unknown): value is SyncFriendRequestView {
  if (!isRecord(value)) return false;
  return isSnowflakeId(value.id) && isSnowflakeId(value.requester_id) &&
    isSnowflakeId(value.target_id) && value.requester_id !== value.target_id &&
    typeof value.message === 'string' && value.status === 'pending' &&
    typeof value.created_at === 'string' &&
    (value.resolved_at === undefined || value.resolved_at === null);
}

export function isUserBlockView(value: unknown): value is UserBlockView {
  if (!isRecord(value)) return false;
  return isSnowflakeId(value.user_id) && typeof value.created_at === 'string';
}

export function isStickerFavoriteView(value: unknown): value is StickerFavoriteView {
  if (!isRecord(value)) return false;
  return isSnowflakeId(value.file_id) && typeof value.saved_at === 'string' &&
    value.saved_at.length > 0 && value.saved_at.length <= 64;
}

export function isStickerFavoriteResult(value: unknown): value is StickerFavoriteResult {
  if (!isRecord(value)) return false;
  return isSnowflakeId(value.file_id) && typeof value.saved_at === 'string' &&
    value.saved_at.length > 0 && value.saved_at.length <= 64;
}

function isSyncPage<T>(value: unknown, isItem: (item: unknown) => item is T): value is { items: T[]; has_more: boolean } {
  return isRecord(value) && Array.isArray(value.items) && value.items.every(isItem) &&
    typeof value.has_more === 'boolean';
}

export function isSyncResponse(value: unknown): value is SyncResponse {
  if (!isRecord(value) || !isV5Token(value.token)) return false;
  if (!isSyncPage(value.control, isSyncControlEvent)) return false;
  if (!isSyncPage(value.rooms, isRoomSummary)) return false;
  if (!isSyncPage(value.contacts, isContactView)) return false;
  if (!isSyncPage(value.friend_requests, isSyncFriendRequestView)) return false;
  if (!isSyncPage(value.blocks, isUserBlockView)) return false;
  if (!isSyncPage(value.sticker_favorites, isStickerFavoriteView)) return false;
  return true;
}

export function isContactRequestCreateResult(value: unknown): value is ContactRequestCreateResult {
  if (!isRecord(value)) return false;
  const outcome = value.outcome;
  if (outcome === 'pending' || outcome === 'accepted') {
    if (!isFriendRequestView(value.request)) return false;
    if (outcome === 'pending') return value.request.status === 'pending';
    return value.request.status === 'accepted';
  }
  if (outcome === 'already_friends') return value.request === null;
  return false;
}

export function isContactRequestAcceptResult(value: unknown): value is ContactRequestAcceptResult {
  if (!isRecord(value)) return false;
  return isFriendRequestView(value.request) && value.request.status === 'accepted' &&
    typeof value.friendship_created === 'boolean';
}

export function isContactRequestActionResult(value: unknown): value is ContactRequestActionResult {
  if (!isRecord(value)) return false;
  return isFriendRequestView(value.request) &&
    (value.request.status === 'accepted' || value.request.status === 'rejected' || value.request.status === 'cancelled');
}

export function isContactRemarkResult(value: unknown): value is ContactRemarkResult {
  if (!isRecord(value)) return false;
  return isSnowflakeId(value.user_id) && isNullableString(value.remark) &&
    (value.remark === null || value.remark.length > 0);
}

export function isContactBatchRemarkResult(value: unknown): value is ContactBatchRemarkResult {
  if (!isRecord(value) || !Array.isArray(value.results) || value.results.length < 1 || value.results.length > 100) {
    return false;
  }
  const seen = new Set<string>();
  for (const row of value.results) {
    if (!isRecord(row) || !isSnowflakeId(row.user_id) || seen.has(row.user_id)) return false;
    seen.add(row.user_id);
    if (row.outcome === 'updated' || row.outcome === 'unchanged') {
      if (row.code !== null) return false;
      continue;
    }
    if (row.outcome === 'error') {
      if (typeof row.code !== 'string' || row.code.length === 0) return false;
      continue;
    }
    return false;
  }
  return true;
}

export function isNull(value: unknown): value is null {
  return value === null;
}
