import test from 'node:test';
import assert from 'node:assert/strict';
import { MAX_MESSAGE_CONTENT_BYTES } from '../src/shared/lib/bytes.ts';
import { parseMessageContent } from '../src/shared/lib/file-content.ts';
import {
  PROTOCOL_VERSION,
  WS_SUBPROTOCOL,
  isRetryableSendErrorCode,
  parseServerFrame,
} from '../src/shared/realtime/protocol.ts';

const room = '9007199254740993001';
const user = '9007199254740993002';
const message = '9007199254740993003';
const event = '9223372036854775807';
const legacyUuid = '01a27d62-7daf-7c73-ab5f-6c8e4709ac11';
const metadata = {
  sender_platform: 'windows',
  options: {
    is_not_notification: true, is_send_msg: true, is_history: true, is_persistent: true,
    is_offline_push: true, is_unread_count: true, is_conversation_update: true,
    is_sender_sync: true, is_not_private: true, is_sender_conversation_update: true,
    is_reaction_from_cache: true,
  },
  at_user_id_list: [], at_all: false, attached_info: '', ex: '', offline_push_info: null,
  client_format_version: 1,
};

test('protocol v5 accepts a scoped RTC call view and rejects internal media fields', () => {
  const frame = {
    type: 'call.changed', version: 5, event_id: event,
    data: {
      call_id: message, room_id: room, initiator_user_id: user, media_kind: 'video',
      state: 'joining', version: 2, room_generation: 1, created_at: '2026-12-19T05:00:00Z',
      ring_deadline: '2026-12-19T05:00:30Z', connected_at: null, ended_at: null, end_reason: null,
      my_seat: { state: 'joining', on_this_device: true, media_state: 'connecting' },
    },
  };
  assert.deepEqual(parseServerFrame(JSON.stringify(frame)), frame);
  assert.equal(parseServerFrame(JSON.stringify({ ...frame, data: { ...frame.data, token: 'private' } })), null);
  assert.equal(parseServerFrame(JSON.stringify({ ...frame, data: { ...frame.data,
    my_seat: { ...frame.data.my_seat, provider_sid: 'private' },
  } })), null);
  assert.equal(parseServerFrame(JSON.stringify({ ...frame, data: { ...frame.data, state: 'ended' } })), null);
  assert.equal(parseServerFrame(JSON.stringify({ ...frame, data: { ...frame.data, version: 0 } })), null);
});

test('protocol v5 accepts presence snapshots/updates and rejects session or ordering leaks', () => {
  const snapshot = {
    type: 'presence.snapshot', version: PROTOCOL_VERSION, request_id: 'presence-request-1',
    subscriptions: [
      { user_id: room, online_platforms: ['ios', 'win32'] },
      { user_id: user, online_platforms: [] },
    ],
    server_time: '2026-12-19T05:00:00Z',
  };
  assert.deepEqual(parseServerFrame(JSON.stringify(snapshot)), snapshot);
  const updated = {
    type: 'presence.updated', version: PROTOCOL_VERSION, event_id: event,
    data: { user_id: user, online_platforms: ['web'] },
  };
  assert.deepEqual(parseServerFrame(JSON.stringify(updated)), updated);
  assert.ok(parseServerFrame(JSON.stringify({ ...snapshot, request_id: legacyUuid })));

  const base = { user_id: room, online_platforms: ['win32'] };
  for (const invalid of [
    { ...snapshot, subscriptions: [{ ...base, device_id: 'private' }] },
    { ...snapshot, subscriptions: [base, { ...base, user_id: room }] },
    { ...snapshot, subscriptions: [snapshot.subscriptions[1], snapshot.subscriptions[0]] },
    { ...snapshot, subscriptions: [{ ...base, online_platforms: ['win32', 'win32'] }] },
    { ...snapshot, subscriptions: [{ ...base, online_platforms: ['x'.repeat(33)] }] },
    { ...snapshot, subscriptions: [{ ...base, online_platforms: Array.from({ length: 65 }, (_, index) => `p${index}`) }] },
    { ...snapshot, subscriptions: Array.from({ length: 1001 }, (_, index) => ({
      user_id: String(9007199254741000000n + BigInt(index)),
      online_platforms: [],
    })) },
    { ...snapshot, request_id: '' },
    { ...snapshot, subscriptions: [base], server_time: '' },
    { ...snapshot, subscriptions: [base], background: true },
    { ...updated, data: { ...updated.data, connection_id: user } },
    { ...updated, data: { ...updated.data, online_platforms: ['web', 'web'] } },
    { ...updated, event_id: room, version: PROTOCOL_VERSION, data: { ...updated.data, background: false } },
  ]) {
    assert.equal(parseServerFrame(JSON.stringify(invalid)), null);
  }
});

function created(extra = {}, dataExtra = {}) {
  return {
    type: 'message.created', version: PROTOCOL_VERSION, event_id: event,
    data: {
      message_id: message, room_id: room, room_seq: 7, sender_id: user, client_msg_id: 'client-1',
      message_version: 1, content_type: 'text/plain', content: '同频',
      created_at: '2026-12-16T00:00:00Z', room_acl_version: 2, metadata, ...dataExtra,
    },
    ...extra,
  };
}

function updated(extra = {}, dataExtra = {}) {
  return {
    type: 'message.updated', version: PROTOCOL_VERSION, event_id: event,
    data: {
      message_id: message, room_id: room, room_seq: 7, message_version: 2, change_cursor: 10,
      room_acl_version: 2, recalled_at: '2026-12-16T00:00:01Z', recalled_by: user, ...dataExtra,
    },
    ...extra,
  };
}

test('protocol v5 accepts bounded ephemeral data with no durable position', () => {
  const base = {
    type: 'message.ephemeral', version: PROTOCOL_VERSION, event_id: event,
    data: {
      message_id: message, room_id: room, sender_id: user, client_msg_id: 'typing-1',
      content_type: 'typing', content: '{}', created_at: '2026-12-16T00:00:00Z', room_acl_version: 2,
      metadata: { ...metadata, options: { ...metadata.options, is_history: false, is_persistent: false } },
    },
  };
  assert.deepEqual(parseServerFrame(JSON.stringify(base)), base);
  const onlineText = { ...base, data: { ...base.data, content_type: 'text/plain', content: '同频' } };
  assert.deepEqual(parseServerFrame(JSON.stringify(onlineText)), onlineText);
  for (const data of [
    { ...base.data, room_seq: 1 },
    { ...base.data, message_version: 1 },
    { ...base.data, change_cursor: 1 },
    { ...base.data, metadata },
    { ...base.data, content_type: 'typing\n' },
    { ...base.data, content: 'x'.repeat(MAX_MESSAGE_CONTENT_BYTES + 1) },
  ]) assert.equal(parseServerFrame(JSON.stringify({ ...base, data })), null);
});

test('protocol v5 preserves extension content without treating it as renderable markup', () => {
  for (const content_type of ['markdown', 'stream', 'text/html']) {
    const frame = created({}, { content_type, content: '<b>fixture</b>' });
    assert.deepEqual(parseServerFrame(JSON.stringify(frame)), frame);
    assert.deepEqual(parseMessageContent(content_type, frame.data.content), { kind: 'unsupported' });
  }
  assert.equal(parseServerFrame(JSON.stringify(created({}, { content_type: 'typing' }))), null);
  assert.equal(parseServerFrame(JSON.stringify(created({}, { content_type: 'invalid token' }))), null);
  assert.equal(parseServerFrame(JSON.stringify(created({}, { content_type: 'voice', content: '{}' }))), null);
});

test('protocol v5 validates stream identity, live chunk bounds and durable completion', () => {
  const live = {
    type: 'stream.chunk', version: PROTOCOL_VERSION, event_id: event,
    data: { message_id: message, room_id: room, room_seq: 7, sender_id: user, client_msg_id: 'stream-7',
      room_acl_version: 2, start_index: 0, packets: ['正文'], end: false },
  };
  assert.deepEqual(parseServerFrame(JSON.stringify(live)), live);
  const end = { ...live, data: { ...live.data, packets: [], end: true } };
  assert.deepEqual(parseServerFrame(JSON.stringify(end)), end);
  for (const invalid of [
    { room_seq: 0 }, { start_index: -1 }, { packets: [] }, { packets: Array(257).fill('') },
    { packets: ['汉'.repeat(MAX_MESSAGE_CONTENT_BYTES)] }, { message_version: 1 },
  ]) assert.equal(parseServerFrame(JSON.stringify({ ...live, data: { ...live.data, ...invalid } })), null);

  const completed = created({ type: 'stream.completed' }, {
    content_type: 'stream', message_version: 2, change_cursor: 8, completed_at: '2026-12-16T00:00:01Z',
    content: '{"type":"markdown","content":"","packets":["正文"],"end":true}',
  });
  assert.deepEqual(parseServerFrame(JSON.stringify(completed)), completed);
  for (const invalid of [
    { change_cursor: 0 }, { completed_at: '2026-12-15T00:00:00Z' }, { content_type: 'text/plain' },
    { content: completed.data.content.replace('"end":true', '"end":false') },
  ]) assert.equal(parseServerFrame(JSON.stringify({ ...completed, data: { ...completed.data, ...invalid } })), null);
});

test('protocol v5 accepts only the scoped background acknowledgement shape', () => {
  const frame = { type: 'presence.background.updated', version: PROTOCOL_VERSION, request_id: 'background-1',
    background: true, server_time: '2026-12-16T00:00:00Z' };
  assert.deepEqual(parseServerFrame(JSON.stringify(frame)), frame);
  assert.equal(parseServerFrame(JSON.stringify({ ...frame, connection_id: user })), null);
  assert.equal(parseServerFrame(JSON.stringify({ ...frame, background: 'true' })), null);
});

function accepted(extra = {}) {
  return {
    type: 'message.accepted', version: PROTOCOL_VERSION, request_id: 'request-1', client_msg_id: 'client-1',
    message_id: message, room_id: room, created_at: '2026-12-16T00:00:00Z',
    server_time: '2026-12-16T00:00:01Z', ...extra,
  };
}

function readUpdated(extra = {}) {
  return {
    type: 'read.updated', version: PROTOCOL_VERSION, request_id: 'request-2', room_id: room, user_id: user,
    last_read_seq: 7, server_time: '2026-12-16T00:00:01Z', ...extra,
  };
}

test('protocol v5 accepts the exact server frames with Snowflake ID strings', () => {
  assert.equal(PROTOCOL_VERSION, 5);
  assert.equal(WS_SUBPROTOCOL, 'syncwave.ws.v5');
  const frames = [
    { type: 'connection.ready', version: PROTOCOL_VERSION, connection_id: user, user_id: user, server_time: '2026-12-16T00:00:00Z' },
    created(),
    updated(),
    accepted(),
    readUpdated(),
    { type: 'error', version: PROTOCOL_VERSION, code: 'message_in_progress', message: 'in progress', retryable: true, request_id: 'request-3' },
    { type: 'pong', version: PROTOCOL_VERSION, request_id: 'request-4' },
  ];
  for (const frame of frames) assert.ok(parseServerFrame(JSON.stringify(frame)), frame.type);

  const parsedCreated = parseServerFrame(JSON.stringify(created()));
  assert.equal(parsedCreated.version, 5);
  assert.equal(parsedCreated.event_id, event);
  assert.equal(parsedCreated.data.message_id, message);
  assert.equal(parsedCreated.data.room_id, room);
  assert.equal(parsedCreated.data.sender_id, user);
  assert.equal(parsedCreated.data.client_msg_id, 'client-1');
  assert.deepEqual(parsedCreated.data.metadata, metadata);
  assert.equal(Object.hasOwn(parsedCreated.data, 'change_cursor'), false);

  const parsedAccepted = parseServerFrame(JSON.stringify(accepted()));
  assert.equal(parsedAccepted.type, 'message.accepted');
  assert.equal(parsedAccepted.request_id, 'request-1');
  assert.equal(parsedAccepted.client_msg_id, 'client-1');
  assert.equal(parsedAccepted.message_id, message);
  assert.equal(parsedAccepted.room_id, room);
  assert.equal(parsedAccepted.created_at, '2026-12-16T00:00:00Z');
  assert.equal(parsedAccepted.server_time, '2026-12-16T00:00:01Z');
  assert.equal(Object.hasOwn(parsedAccepted, 'room_seq'), false);

  const parsedReady = parseServerFrame(JSON.stringify(frames[0]));
  assert.equal(parsedReady.connection_id, user);
  assert.equal(parsedReady.user_id, user);

  const parsedUpdated = parseServerFrame(JSON.stringify(updated()));
  assert.equal(parsedUpdated.data.change_cursor, 10);
});

test('protocol decodes full-size v5 content and requires bounded server metadata', () => {
  const content = '\u0001'.repeat(MAX_MESSAGE_CONTENT_BYTES);
  const parsed = parseServerFrame(JSON.stringify(created({}, { content })));
  assert.equal(parsed?.data.content, content);
  for (const invalid of [
    undefined,
    { ...metadata, sender_platform: 'a'.repeat(33) },
    { ...metadata, options: { ...metadata.options, is_history: 'true' } },
    { ...metadata, at_user_id_list: [user, user] },
    { ...metadata, offline_push_info: { title: 'missing canonical fields' } },
  ]) {
    assert.equal(parseServerFrame(JSON.stringify(created({}, { metadata: invalid }))), null);
  }
});

test('protocol rejects non-current versions, malformed, unknown, and extra-field frames', () => {
  for (const text of [
    'not json', '[]', 'null',
    JSON.stringify({ type: 'unknown', version: PROTOCOL_VERSION }),
    JSON.stringify({ type: 'pong', version: PROTOCOL_VERSION + 1 }),
    JSON.stringify({ type: 'pong', version: String(PROTOCOL_VERSION) }),
    JSON.stringify({ type: 'pong', version: PROTOCOL_VERSION, extra: true }),
    JSON.stringify(created({ version: PROTOCOL_VERSION + 1 })),
    JSON.stringify(updated({ version: PROTOCOL_VERSION + 1 })),
    JSON.stringify(accepted({ version: PROTOCOL_VERSION + 1 })),
    JSON.stringify(readUpdated({ version: PROTOCOL_VERSION + 1 })),
    JSON.stringify(created({ extra: true })),
    JSON.stringify(created({}, { extra: true })),
    JSON.stringify(created({}, { change_cursor: 9 })),
    JSON.stringify(created({}, { client_msg_id: 'a'.repeat(65) })),
    JSON.stringify(created({}, { content_type: 'text html' })),
    JSON.stringify(created({}, { content: 'x'.repeat(MAX_MESSAGE_CONTENT_BYTES + 1) })),
    JSON.stringify({ ...created(), type: 'message.updated' }),
    JSON.stringify(accepted({ room_seq: 7 })),
    JSON.stringify(accepted({ extra: true })),
    JSON.stringify(accepted({ created_at: '' })),
    JSON.stringify(accepted({ server_time: '' })),
    JSON.stringify({ type: 'connection.ready', version: PROTOCOL_VERSION + 1, connection_id: user, user_id: user, server_time: 'x' }),
    JSON.stringify({ type: 'connection.ready', version: PROTOCOL_VERSION, connection_id: user, user_id: user, server_time: 'x', extra: 1 }),
  ]) {
    assert.equal(parseServerFrame(text), null);
  }
});

test('protocol rejects UUID, zero, leading-zero, signed, and out-of-range entity identifiers', () => {
  const badIds = [
    legacyUuid,
    '0', '00', '01', '0123', '-1', '+1', ' 1', '1 ', '',
    '9223372036854775808', '9999999999999999999', '12345678901234567890',
    'not-a-snowflake', 123,
  ];
  for (const badId of badIds) {
    assert.equal(parseServerFrame(JSON.stringify(created({}, { message_id: badId }))), null, `message_id=${badId}`);
    assert.equal(parseServerFrame(JSON.stringify(created({}, { room_id: badId }))), null, `room_id=${badId}`);
    assert.equal(parseServerFrame(JSON.stringify(created({}, { sender_id: badId }))), null, `sender_id=${badId}`);
    assert.equal(parseServerFrame(JSON.stringify(created({ event_id: badId }))), null, `event_id=${badId}`);
    assert.equal(parseServerFrame(JSON.stringify(updated({}, { recalled_by: badId }))), null, `recalled_by=${badId}`);
    assert.equal(parseServerFrame(JSON.stringify(accepted({ message_id: badId }))), null, `accepted message_id=${badId}`);
    assert.equal(parseServerFrame(JSON.stringify(accepted({ room_id: badId }))), null, `accepted room_id=${badId}`);
    assert.equal(parseServerFrame(JSON.stringify(readUpdated({ room_id: badId }))), null, `read room_id=${badId}`);
    assert.equal(parseServerFrame(JSON.stringify(readUpdated({ user_id: badId }))), null, `read user_id=${badId}`);
    assert.equal(parseServerFrame(JSON.stringify({
      type: 'connection.ready', version: PROTOCOL_VERSION, connection_id: badId, user_id: user, server_time: 'x',
    })), null, `connection_id=${badId}`);
    assert.equal(parseServerFrame(JSON.stringify({
      type: 'connection.ready', version: PROTOCOL_VERSION, connection_id: user, user_id: badId, server_time: 'x',
    })), null, `ready user_id=${badId}`);
  }
  assert.equal(parseServerFrame(JSON.stringify(updated({}, {
    message_id: legacyUuid, room_id: legacyUuid, recalled_by: legacyUuid,
  }))), null);
});

test('protocol keeps client_msg_id and request_id opaque instead of Snowflake-validating them', () => {
  for (const opaque of ['client-1', 'request:retry.2', legacyUuid]) {
    assert.ok(parseServerFrame(JSON.stringify(created({}, { client_msg_id: opaque }))), `client_msg_id=${opaque}`);
    assert.ok(parseServerFrame(JSON.stringify(accepted({ client_msg_id: opaque }))), `accepted client_msg_id=${opaque}`);
    assert.ok(parseServerFrame(JSON.stringify(accepted({ request_id: opaque }))), `accepted request_id=${opaque}`);
    assert.ok(parseServerFrame(JSON.stringify(readUpdated({ request_id: opaque }))), `read request_id=${opaque}`);
    assert.ok(parseServerFrame(JSON.stringify({
      type: 'error', version: PROTOCOL_VERSION, code: 'x', message: 'y', retryable: false, request_id: opaque,
    })), `error request_id=${opaque}`);
    assert.ok(parseServerFrame(JSON.stringify({ type: 'pong', version: PROTOCOL_VERSION, request_id: opaque })), `pong request_id=${opaque}`);
  }
});

test('protocol rejects content on updated frames and invalid non-identifier fields', () => {
  const frame = updated();
  assert.ok(parseServerFrame(JSON.stringify(frame)));
  frame.data.content = 'leak';
  assert.equal(parseServerFrame(JSON.stringify(frame)), null);
  assert.equal(parseServerFrame(JSON.stringify({ type: 'error', version: PROTOCOL_VERSION, code: 'x', message: 'y', retryable: 'no' })), null);
});

test('protocol classifies v5 retryable send result codes separately from permanent rejections', () => {
  for (const code of [
    'message_in_progress', 'message_queue_unavailable', 'message_state_unavailable',
    'message_pending_persistence', 'dependency_unavailable', 'network_error', 'timeout',
  ]) {
    assert.equal(isRetryableSendErrorCode(code), true, code);
  }
  for (const code of ['message_conflict', 'muted', 'mute_all_active', 'invalid_request', 'invalid_content', 'not_room_member']) {
    assert.equal(isRetryableSendErrorCode(code), false, code);
  }
});

test('protocol v5 accepts image/file/sticker canonical file content and rejects metadata/malformed content', () => {
  const fileId = '9007199254740993004';
  const canonical = `{"file_id":"${fileId}"}`;
  for (const contentType of ['image', 'file', 'sticker']) {
    const parsed = parseServerFrame(JSON.stringify(created({}, { content_type: contentType, content: canonical })));
    assert.ok(parsed, contentType);
    assert.equal(parsed.data.content_type, contentType);
    assert.equal(parsed.data.content, canonical);
  }
  for (const bad of [
    `{"file_id": "${fileId}"}`,
    `{"file_id":"${fileId}","name":"x.png"}`,
    `{"file_id":${fileId}}`,
    `[{"file_id":"${fileId}"}]`,
    '{}',
    `{"file_id":"${fileId}","file_id":"${fileId}"}`,
    'not json',
    'x'.repeat(8193),
  ]) {
    assert.equal(parseServerFrame(JSON.stringify(created({}, { content_type: 'image', content: bad }))), null, bad.slice(0, 40));
  }
  assert.equal(parseServerFrame(JSON.stringify(created({}, { content_type: '', content: 'hi' }))), null);
});
