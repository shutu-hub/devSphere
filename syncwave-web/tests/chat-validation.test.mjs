import test from 'node:test';
import assert from 'node:assert/strict';
import {
  isAfterChangePage,
  isContactBatchRemarkResult,
  isContactRemarkResult,
  isContactRequestAcceptResult,
  isContactRequestActionResult,
  isContactRequestCreateResult,
  isContactView,
  isFriendRequestView,
  isMessageAcceptedAck,
  isMessagePage,
  isMessageSendStatus,
  isMessageView,
  isReadResponse,
  isRoomDetail,
  isRoomMemberPage,
  isRoomMemberView,
  isRoomPinView,
  isRoomSummary,
  isStickerFavoriteResult,
  isStickerFavoriteView,
  isSyncFriendRequestView,
  isSyncResponse,
  isUserBlockView,
  isUserProfile,
  isV5Token,
} from '../src/shared/api/chat-validation.ts';

const room = '9007199254740993001';
const user = '9007199254740993002';
const other = '9007199254740993005';
const messageId = '9007199254740993003';
const timestamp = '2026-12-16T00:00:00Z';

test('send status retains the distinction between accepted, persisted, and terminal failure', () => {
  const base = {
    room_id: room, client_msg_id: 'client-1', server_time: timestamp,
    message_id: null, room_seq: null, message_version: null, failure_code: null,
  };
  assert.equal(isMessageSendStatus({ ...base, state: 'not_found' }), true);
  assert.equal(isMessageSendStatus({ ...base, state: 'accepted', message_id: messageId }), true);
  assert.equal(isMessageSendStatus({ ...base, state: 'persisted', message_id: messageId, room_seq: 2, message_version: 1 }), true);
  assert.equal(isMessageSendStatus({ ...base, state: 'failed', message_id: messageId, failure_code: 'room_seq_conflict' }), true);
  assert.equal(isMessageSendStatus({ ...base, state: 'accepted', message_id: messageId, room_seq: 2 }), false);
  assert.equal(isMessageSendStatus({ ...base, state: 'persisted', message_id: messageId, room_seq: 2 }), false);
  assert.equal(isMessageSendStatus({ ...base, state: 'failed', message_id: messageId }), false);
});
const legacyUuid = '01a27d62-7daf-7c73-ab5f-6c8e4709ac11';

const message = {
  id: messageId, room_id: room, room_seq: 7, sender_id: user, client_msg_id: 'client-1',
  content_type: 'text/plain', content: 'hi', version: 1,
  recalled_at: null, recalled_by: null, created_at: timestamp, updated_at: timestamp,
};

const membership = {
  membership_epoch: 1, role: 'owner', join_seq: 1, last_read_seq: 1, muted_until: null,
  pinned: false, preferences_version: 1,
};
const roomSummary = {
  id: room, type: 'group', name: 'P1', created_by: user,
  last_seq: 7, last_change_seq: 9, acl_version: 1,
  status: 'active', mute_all: false, profile_version: 1, avatar_file_id: null,
  last_activity_at: timestamp, created_at: timestamp, membership,
  has_unread: false, last_message: message,
};

const member = {
  user_id: user, role: 'member', membership_epoch: 1, join_seq: 1,
  muted_until: null, joined_at: timestamp,
};

const contact = { user_id: other, remark: null, created_at: timestamp };
const pendingRequest = {
  id: messageId, requester_id: user, target_id: other, message: 'hi',
  status: 'pending', created_at: timestamp, resolved_at: null,
};
const syncRequest = {
  id: messageId, requester_id: user, target_id: other, message: '',
  status: 'pending', created_at: timestamp,
};
const block = { user_id: other, created_at: timestamp };

function syncResponse(overrides = {}) {
  return {
    token: 'v5.token',
    control: { items: [], has_more: false },
    rooms: { items: [roomSummary], has_more: false },
    contacts: { items: [contact], has_more: false },
    friend_requests: { items: [syncRequest], has_more: false },
    blocks: { items: [block], has_more: false },
    sticker_favorites: { items: [{ file_id: other, saved_at: timestamp }], has_more: false },
    ...overrides,
  };
}

test('response validators accept Snowflake IDs above 2^53 and keep opaque client_msg_id', () => {
  assert.equal(isMessageView(message), true);
  assert.equal(isMessageView({ ...message, client_msg_id: 'client:retry.2' }), true);
  assert.equal(isRoomSummary(roomSummary), true);
  assert.equal(isRoomDetail({ ...roomSummary, announcement: '', member_count: 2 }), true);
  assert.equal(isRoomMemberView(member), true);
  assert.equal(isRoomMemberPage({ items: [member], has_more: false, next_cursor: null, acl_version: 1 }), true);
  assert.equal(isUserProfile({
    id: user, username: 'alice', display_name: 'Alice', bio: '', avatar_url: null,
    created_at: timestamp, updated_at: timestamp,
  }), true);
  assert.equal(isMessagePage({
    items: [message], has_more: true, next_before_seq: 7, next_after_seq: null, change_token: 'v5.token',
  }), true);
  assert.equal(isAfterChangePage({ items: [message], has_more: false, next: 'v5.token' }), true);
  assert.equal(isMessageAcceptedAck({
    message_id: messageId, room_id: room, client_msg_id: 'client-1', created_at: timestamp,
  }), true);
  assert.equal(isReadResponse({ room_id: room, last_read_seq: 7 }), true);
  assert.equal(isContactView(contact), true);
  assert.equal(isContactView({ ...contact, remark: '备注' }), true);
  assert.equal(isSyncFriendRequestView(syncRequest), true);
  assert.equal(isUserBlockView(block), true);
  assert.equal(isSyncResponse(syncResponse()), true);
  assert.equal(isSyncResponse(syncResponse({
    contact_extra: true,
    contacts: { items: [], has_more: true },
    friend_requests: { items: [], has_more: false },
    blocks: { items: [], has_more: false },
  })), true, 'empty collection pages remain valid');
});

test('HTTP acceptance response validates the current queue shape and rejects extra fields', () => {
  const accepted = { message_id: messageId, room_id: room, client_msg_id: 'client-1', created_at: timestamp };
  const ack = isMessageAcceptedAck;
  assert.equal(ack(accepted), true);
  assert.equal(ack({ ...accepted, room_seq: 7 }), false, 'room_seq is no longer part of acceptance');
  assert.equal(ack({ ...accepted, message_id: legacyUuid }), false);
  assert.equal(ack({ ...accepted, room_id: legacyUuid }), false);
  assert.equal(ack({ ...accepted, client_msg_id: 'bad id' }), false);
  assert.equal(ack({ ...accepted, created_at: '' }), false);
  assert.equal(ack({ message_id: messageId, room_id: room, room_seq: 7, client_msg_id: 'client-1', created_at: timestamp }), false);
  const withoutClient = { ...accepted };
  delete withoutClient.client_msg_id;
  assert.equal(ack(withoutClient), false);
  assert.equal(ack({ ...accepted, extra: true }), false);
  assert.equal(ack(null), false);
});

test('current token gate rejects non-current, malformed, and oversized opaque tokens', () => {
  assert.equal(isV5Token('v5.abc.def'), true);
  for (const token of ['v6.abc.def', 'v5.', 'v5', '', 42, null, `v5.${'a'.repeat(9000)}`]) {
    assert.equal(isV5Token(token), false, String(token).slice(0, 20));
  }
  assert.equal(isSyncResponse(syncResponse({ token: 'v6.abc.def' })), false);
  assert.equal(isMessagePage({
    items: [message], has_more: false, next_before_seq: null, next_after_seq: null, change_token: 'v6.token',
  }), false);
  assert.equal(isAfterChangePage({ items: [message], has_more: false, next: 'v6.token' }), false);
});

test('response validators reject UUID and malformed entity identifiers', () => {
  assert.equal(isMessageView({ ...message, id: legacyUuid }), false);
  assert.equal(isMessageView({ ...message, room_id: legacyUuid }), false);
  assert.equal(isMessageView({ ...message, sender_id: legacyUuid }), false);
  assert.equal(isMessageView({ ...message, recalled_by: legacyUuid, recalled_at: timestamp }), false);
  assert.equal(isMessageView({ ...message, id: '0' }), false);
  assert.equal(isMessageView({ ...message, id: '01' }), false);
  assert.equal(isMessageView({ ...message, id: '9223372036854775808' }), false);
  assert.equal(isMessageView({ ...message, id: 123 }), false);

  assert.equal(isRoomSummary({ ...roomSummary, id: legacyUuid }), false);
  assert.equal(isRoomSummary({ ...roomSummary, created_by: legacyUuid }), false);
  assert.equal(isRoomSummary({ ...roomSummary, last_message: { ...message, id: legacyUuid } }), false);
  assert.equal(isRoomDetail({ ...roomSummary, member_count: 2, id: legacyUuid, announcement: '' }), false);
  assert.equal(isRoomMemberView({ ...member, user_id: legacyUuid }), false);
  assert.equal(isMessagePage({ items: [{ ...message, room_id: legacyUuid }], has_more: false, next_before_seq: null, next_after_seq: null, change_token: 'v5.token' }), false);
  assert.equal(isAfterChangePage({ items: [{ ...message, sender_id: legacyUuid }], has_more: false, next: 'v5.token' }), false);
  assert.equal(isMessageAcceptedAck({ message_id: legacyUuid, room_id: room, client_msg_id: 'client-1', created_at: timestamp }), false);
  assert.equal(isReadResponse({ room_id: legacyUuid, last_read_seq: 7 }), false);
  assert.equal(isUserProfile({
    id: legacyUuid, username: 'alice', display_name: 'Alice', bio: '', avatar_url: null,
    created_at: timestamp, updated_at: timestamp,
  }), false);
  assert.equal(isSyncResponse(syncResponse({
    control: {
      items: [{ control_seq: 1, room_id: legacyUuid, event_type: 'room.added', membership_epoch: 1, acl_version: 1, occurred_at: timestamp }],
      has_more: false,
    },
  })), false);
  assert.equal(isSyncResponse(syncResponse({ rooms: { items: [{ ...roomSummary, id: legacyUuid }], has_more: false } })), false);
  assert.equal(isContactView({ ...contact, user_id: legacyUuid }), false);
  assert.equal(isSyncFriendRequestView({ ...syncRequest, id: legacyUuid }), false);
  assert.equal(isUserBlockView({ ...block, user_id: legacyUuid }), false);
});

test('G2 room summary/member fields are required and strictly validated', () => {
  for (const field of ['status', 'mute_all', 'profile_version', 'acl_version', 'avatar_file_id']) {
    const without = { ...roomSummary };
    delete without[field];
    assert.equal(isRoomSummary(without), false, `missing ${field}`);
  }
  assert.equal(isRoomSummary({ ...roomSummary, status: 'deleted' }), false);
  assert.equal(isRoomSummary({ ...roomSummary, status: 'active', mute_all: 'no' }), false);
  assert.equal(isRoomSummary({ ...roomSummary, profile_version: 0 }), false);
  assert.equal(isRoomSummary({ ...roomSummary, profile_version: 'v1' }), false);
  assert.equal(isRoomSummary({ ...roomSummary, avatar_file_id: other }), true);
  assert.equal(isRoomSummary({ ...roomSummary, avatar_file_id: legacyUuid }), false);
  const membershipWithoutMute = { ...membership };
  delete membershipWithoutMute.muted_until;
  assert.equal(isRoomSummary({ ...roomSummary, membership: membershipWithoutMute }), false);
  assert.equal(isRoomSummary({ ...roomSummary, membership: { ...membership, muted_until: 5 } }), false);
  assert.equal(isRoomSummary({ ...roomSummary, membership: { ...membership, muted_until: timestamp } }), true);
  assert.equal(isRoomSummary({ ...roomSummary, membership: { ...membership, role: 'admin' } }), true);
  assert.equal(isRoomSummary({ ...roomSummary, membership: { ...membership, pinned: true, preferences_version: 2 } }), true);
  const membershipWithoutPinned = { ...membership };
  delete membershipWithoutPinned.pinned;
  assert.equal(isRoomSummary({ ...roomSummary, membership: membershipWithoutPinned }), false, 'pinned is required');
  const membershipWithoutPreferences = { ...membership };
  delete membershipWithoutPreferences.preferences_version;
  assert.equal(isRoomSummary({ ...roomSummary, membership: membershipWithoutPreferences }), false,
    'preferences_version is required');
  assert.equal(isRoomSummary({ ...roomSummary, membership: { ...membership, pinned: 'yes' } }), false);
  assert.equal(isRoomSummary({ ...roomSummary, membership: { ...membership, preferences_version: 0 } }), false);
  assert.equal(isRoomSummary({ ...roomSummary, membership: { ...membership, preferences_version: 1.5 } }), false);

  assert.equal(isRoomDetail({ ...roomSummary, member_count: 2 }), false, 'announcement is required');
  assert.equal(isRoomDetail({ ...roomSummary, member_count: 2, announcement: 'x'.repeat(501) }), false);
  assert.equal(isRoomDetail({ ...roomSummary, member_count: -1, announcement: '' }), false);
  assert.equal(isRoomMemberPage({ items: [member], has_more: false, next_cursor: null }), false, 'acl_version is required');
  assert.equal(isRoomMemberPage({ items: [member], has_more: false, next_cursor: null, acl_version: 0 }), false);
  assert.equal(isRoomMemberView({ ...member, role: 'admin', muted_until: timestamp }), true);
  assert.equal(isRoomMemberView({ ...member, muted_until: 5 }), false);
});

test('sync v5 sticker favorites page is required and strictly shaped', () => {
  const item = { file_id: other, saved_at: timestamp };
  assert.equal(isStickerFavoriteView(item), true);
  assert.equal(isStickerFavoriteView({ ...item, file_id: legacyUuid }), false);
  assert.equal(isStickerFavoriteView({ ...item, saved_at: '' }), false);
  assert.equal(isStickerFavoriteResult({ file_id: other, saved_at: timestamp }), true);
  assert.equal(isStickerFavoriteResult({ file_id: other }), false);
  assert.equal(isSyncResponse(syncResponse({
    sticker_favorites: { items: [item], has_more: true },
  })), true);
  assert.equal(isSyncResponse(syncResponse({
    token: 'v6.token',
  })), false, 'non-current sync token is rejected');
  assert.equal(isSyncResponse(syncResponse({
    sticker_favorites: { items: [{ file_id: other }], has_more: false },
  })), false);
});

test('current G2 sync pages reject missing/invalid segments and non-pending requests', () => {
  for (const segment of ['contacts', 'friend_requests', 'blocks', 'sticker_favorites']) {
    const without = syncResponse();
    delete without[segment];
    assert.equal(isSyncResponse(without), false, `missing ${segment}`);
  }
  assert.equal(isSyncResponse(syncResponse({ contacts: { items: [contact], has_more: 'no' } })), false);
  assert.equal(isSyncResponse(syncResponse({ contacts: { items: [{ ...contact, remark: 7 }], has_more: false } })), false);
  assert.equal(isSyncResponse(syncResponse({ blocks: { items: [{ user_id: other }], has_more: false } })), false);
  assert.equal(isSyncResponse(syncResponse({ friend_requests: { items: [{ ...syncRequest, status: 'accepted' }], has_more: false } })), false);
  assert.equal(isSyncResponse(syncResponse({ friend_requests: { items: [{ ...syncRequest, status: 'accepted', resolved_at: timestamp }], has_more: false } })), false);
  assert.equal(isSyncResponse(syncResponse({ friend_requests: { items: [{ ...syncRequest, target_id: syncRequest.requester_id }], has_more: false } })), false);
});

test('G2 write response validators accept only consistent outcomes and statuses', () => {
  assert.equal(isContactRequestCreateResult({ outcome: 'pending', request: pendingRequest }), true);
  assert.equal(isContactRequestCreateResult({
    outcome: 'accepted', request: { ...pendingRequest, status: 'accepted', resolved_at: timestamp },
  }), true);
  assert.equal(isContactRequestCreateResult({ outcome: 'already_friends', request: null }), true);
  assert.equal(isContactRequestCreateResult({ outcome: 'pending', request: null }), false);
  assert.equal(isContactRequestCreateResult({ outcome: 'already_friends', request: pendingRequest }), false);
  assert.equal(isContactRequestCreateResult({ outcome: 'accepted', request: pendingRequest }), false);
  assert.equal(isContactRequestCreateResult({ outcome: 'blocked', request: null }), false);

  assert.equal(isContactRequestAcceptResult({
    request: { ...pendingRequest, status: 'accepted', resolved_at: timestamp },
    friendship_created: true,
  }), true);
  assert.equal(isContactRequestAcceptResult({ request: pendingRequest, friendship_created: true }), false);
  assert.equal(isContactRequestAcceptResult({
    request: { ...pendingRequest, status: 'accepted', resolved_at: timestamp },
    friendship_created: 'yes',
  }), false);
  assert.equal(isContactRequestActionResult({
    request: { ...pendingRequest, status: 'rejected', resolved_at: timestamp },
  }), true);
  assert.equal(isContactRequestActionResult({
    request: { ...pendingRequest, status: 'accepted', resolved_at: null },
  }), false);
  assert.equal(isContactRemarkResult({ user_id: other, remark: '备注' }), true);
  assert.equal(isContactRemarkResult({ user_id: other, remark: null }), true);
  assert.equal(isContactRemarkResult({ user_id: other, remark: '' }), false);
  assert.equal(isContactRemarkResult({ user_id: legacyUuid, remark: null }), false);
  assert.equal(isContactBatchRemarkResult({
    results: [
      { user_id: other, outcome: 'updated', code: null },
      { user_id: user, outcome: 'unchanged', code: null },
      { user_id: room, outcome: 'error', code: 'friendship_required' },
    ],
  }), true);
  for (const value of [
    null,
    {},
    { results: [] },
    { results: [{ user_id: other, outcome: 'updated', code: 'friendship_required' }] },
    { results: [{ user_id: other, outcome: 'error', code: null }] },
    { results: [{ user_id: other, outcome: 'other', code: null }] },
    { results: [{ user_id: legacyUuid, outcome: 'updated', code: null }] },
    { results: [
      { user_id: other, outcome: 'updated', code: null },
      { user_id: other, outcome: 'unchanged', code: null },
    ] },
    { results: Array.from({ length: 101 }, (_, index) => ({
      user_id: String(9007199254740993000n + BigInt(index)),
      outcome: 'updated',
      code: null,
    })) },
  ]) {
    assert.equal(isContactBatchRemarkResult(value), false, JSON.stringify(value));
  }

  assert.equal(isFriendRequestView({ ...pendingRequest, status: 'accepted', resolved_at: timestamp }), true);
  assert.equal(isFriendRequestView({ ...pendingRequest, status: 'accepted', resolved_at: null }), false);
  assert.equal(isFriendRequestView({ ...pendingRequest, resolved_at: timestamp }), false);

  assert.equal(isRoomPinView({
    room_id: room, membership_epoch: 2, pinned: true, preferences_version: 3,
  }), true);
  assert.equal(isRoomPinView({
    room_id: room, membership_epoch: 2, pinned: false, preferences_version: 1,
  }), true);
  assert.equal(isRoomPinView({
    room_id: legacyUuid, membership_epoch: 2, pinned: true, preferences_version: 3,
  }), false);
  assert.equal(isRoomPinView({
    room_id: room, membership_epoch: 0, pinned: true, preferences_version: 3,
  }), true, 'membership_epoch uses the existing safe-integer rule');
  assert.equal(isRoomPinView({
    room_id: room, membership_epoch: 1.5, pinned: true, preferences_version: 3,
  }), false);
  assert.equal(isRoomPinView({
    room_id: room, membership_epoch: 2, pinned: 'true', preferences_version: 3,
  }), false);
  assert.equal(isRoomPinView({
    room_id: room, membership_epoch: 2, pinned: true, preferences_version: 0,
  }), false);
  assert.equal(isRoomPinView({ room_id: room, pinned: true, preferences_version: 3 }), false,
    'membership_epoch is required');
});
