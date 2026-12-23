import test from 'node:test';
import assert from 'node:assert/strict';
import http from 'node:http';
import {
  CHAT_MAX_REQUEST_BYTES,
  chatError,
  chatRequest,
  chatTransportError,
  sendChatRequest,
  validateChatRequest,
} from '../electron/chat-policy.mjs';

const room = '9007199254740993001';
const message = '9223372036854775807';
const other = '9007199254740993002';
const requestId = '9007199254740993003';
const legacyUuid = '01a27d62-7daf-7c73-ab5f-6c8e4709ac11';

test('RTC IPC exposes bounded active snapshots and the exact decline command', () => {
  const active = { method: 'GET', path: '/v1/calls/active', query: { limit: '100', cursor: 'v5.YQ.Yg' } };
  assert.equal(validateChatRequest(active).service, 'collaboration');
  const decline = { method: 'POST', path: `/v1/calls/${room}/decline`, body: { command_id: 'c'.repeat(32) } };
  assert.equal(validateChatRequest(decline).service, 'collaboration');
  for (const invalid of [
    { ...active, query: { limit: '101' } },
    { ...active, query: { cursor: 'foreign-token' } },
    { ...decline, body: { command_id: 'C'.repeat(32) } },
    { ...decline, body: { ...decline.body, session_id: room } },
    { ...decline, path: `/v1/calls/${room}/media-authorization`, body: undefined },
    { ...active, path: `/internal/v1/rtc/calls/${room}/delivery` },
  ]) assert.throws(() => validateChatRequest(invalid), { code: 'invalid_request' });
});

test('RTC audio control actions stay on their reviewed routes and bodies', () => {
  const command_id = 'c'.repeat(32);
  assert.equal(validateChatRequest({ method: 'POST', path: `/v1/rooms/${room}/calls`, body: { command_id, media_kind: 'audio' } }).service, 'collaboration');
  for (const action of ['accept', 'cancel', 'leave']) {
    assert.equal(validateChatRequest({ method: 'POST', path: `/v1/calls/${room}/${action}`, body: { command_id } }).service, 'collaboration');
  }
  assert.equal(validateChatRequest({ method:'POST', path: `/v1/rooms/${room}/calls`, body: { command_id, media_kind: 'video' } }).service, 'collaboration');
  assert.throws(() => validateChatRequest({ method:'POST', path: `/v1/rooms/${room}/calls`, body: { command_id, media_kind: 'screen' } }), { code: 'invalid_request' });
});

test('RTC group controls accept only the participant and command contracts', () => {
  const command_id = 'c'.repeat(32);
  const participants = { method: 'GET', path: `/v1/calls/${room}/participants` };
  const invite = { method: 'POST', path: `/v1/calls/${room}/invite`, body: { command_id, invite_user_ids: [other] } };
  const remove = { method: 'POST', path: `/v1/calls/${room}/remove`, body: { command_id, user_id: other } };
  const create = { method: 'POST', path: `/v1/rooms/${room}/calls`, body: { command_id, media_kind: 'video', invite_user_ids: [other] } };
  for (const valid of [participants, invite, remove, create]) {
    assert.equal(validateChatRequest(valid).service, 'collaboration');
  }
  for (const invalid of [
    { ...participants, query: { user_id: other } },
    { ...invite, body: { command_id, invite_user_ids: [] } },
    { ...invite, body: { command_id, invite_user_ids: [other, other] } },
    { ...remove, body: { ...remove.body, device_id: message } },
    { ...create, body: { ...create.body, invite_user_ids: [legacyUuid] } },
    { ...create, body: { ...create.body, invite_user_ids: Array.from({ length: 16 }, (_, index) => String(BigInt(other) + BigInt(index))) } },
  ]) assert.throws(() => validateChatRequest(invalid), { code: 'invalid_request' });
});

test('message reconciliation routes accept only bounded user scope and send identifiers', () => {
  const status = { method: 'GET', path: '/v1/messages/send-status' };
  const query = { room_id: room, client_msg_id: 'client-1' };
  assert.equal(validateChatRequest({ ...status, query }).queryString, `room_id=${room}&client_msg_id=client-1`);
  for (const invalid of [
    {}, { room_id: room }, { ...query, room_id: '01' }, { ...query, client_msg_id: 'a/b' },
    { ...query, user_id: other },
  ]) {
    assert.throws(() => validateChatRequest({ ...status, query: invalid }), { code: 'invalid_request' });
  }

  const bySeq = { method: 'POST', path: '/v1/messages/by-seq' };
  assert.equal(validateChatRequest({ ...bySeq, body: { room_id: room, seqs: [5] } }).service, 'collaboration');
  for (const seqs of [[], [0], [1, 1], ['5'], Array.from({ length: 21 }, (_, index) => index + 1)]) {
    assert.throws(() => validateChatRequest({ ...bySeq, body: { room_id: room, seqs } }), { code: 'invalid_request' });
  }
});

test('chat policy accepts only the reviewed external routes', () => {
  const cases = [
    [{ method: 'GET', path: '/v1/users/by-username/Alice_2' }, 'identity'],
    [{ method: 'GET', path: '/v1/users/1' }, 'identity'],
    [{ method: 'GET', path: '/v1/users/9007199254740993002' }, 'identity'],
    [{ method: 'GET', path: `/v1/users/${room}` }, 'identity'],
    [{ method: 'POST', path: '/v1/rooms', body: { type: 'direct', member_ids: [room] } }, 'collaboration'],
    [{ method: 'POST', path: '/v1/rooms', body: { type: 'group', name: 'Team', member_ids: [room, other] } }, 'collaboration'],
    [{ method: 'GET', path: `/v1/rooms/${room}` }, 'collaboration'],
    [{ method: 'PATCH', path: `/v1/rooms/${room}`, body: { expected_profile_version: 1, name: 'Team' } }, 'collaboration'],
    [{ method: 'PATCH', path: `/v1/rooms/${room}`, body: { expected_profile_version: 2, announcement: '' } }, 'collaboration'],
    [{ method: 'POST', path: `/v1/rooms/${room}/owner-transfer`, body: { target_user_id: other, expected_acl_version: 2 } }, 'collaboration'],
    [{ method: 'PUT', path: `/v1/rooms/${room}/mute-all`, body: { mute_all: true, expected_acl_version: 2 } }, 'collaboration'],
    [{ method: 'DELETE', path: `/v1/rooms/${room}`, query: { expected_acl_version: '2' } }, 'collaboration'],
    [{ method: 'GET', path: `/v1/rooms/${room}/members`, query: { limit: '50' } }, 'collaboration'],
    [{ method: 'POST', path: `/v1/rooms/${room}/members`, body: { user_id: message } }, 'collaboration'],
    [{ method: 'DELETE', path: `/v1/rooms/${room}/members/${message}`, query: { expected_epoch: '1' } }, 'collaboration'],
    [{ method: 'PATCH', path: `/v1/rooms/${room}/members/${message}`, body: { expected_epoch: 1, muted_until: null } }, 'collaboration'],
    [{ method: 'PATCH', path: `/v1/rooms/${room}/members/${message}`, body: { expected_epoch: 1, muted_until: '2026-12-17T00:00:00Z' } }, 'collaboration'],
    [{ method: 'PATCH', path: `/v1/rooms/${room}/members/${message}/role`, body: { expected_epoch: 1, role: 'admin' } }, 'collaboration'],
    [{ method: 'PATCH', path: `/v1/rooms/${room}/members/${message}/role`, body: { expected_epoch: 1, role: 'member' } }, 'collaboration'],
    [{ method: 'GET', path: `/v1/rooms/${room}/messages`, query: { after_change: 'tok', limit: '50' } }, 'collaboration'],
    [{ method: 'POST', path: `/v1/rooms/${room}/messages`, body: { client_msg_id: 'm', content_type: 'text/plain', content: 'hi' } }, 'collaboration'],
    [{ method: 'PUT', path: `/v1/conversations/${room}/read`, body: { target: 'sequence', last_read_seq: 1 } }, 'collaboration'],
    [{ method: 'PUT', path: `/v1/conversations/${room}/read`, body: { target: 'all' } }, 'collaboration'],
    [{ method: 'PUT', path: `/v1/conversations/${room}/read`, body: { target: 'messages', message_ids: [message] } }, 'collaboration'],
    [{ method: 'POST', path: `/v1/rooms/${room}/messages/${message}/recall` }, 'collaboration'],
    [{ method: 'POST', path: `/v1/rooms/${message}/messages/${message}/recall` }, 'collaboration'],
    [{ method: 'PATCH', path: `/v1/conversations/${room}`, body: { pinned: true } }, 'collaboration'],
    [{ method: 'PATCH', path: `/v1/conversations/${room}`, body: { pinned: false } }, 'collaboration'],
    [{ method: 'POST', path: '/v1/contacts/requests', body: { target_id: message } }, 'collaboration'],
    [{ method: 'POST', path: '/v1/contacts/requests', body: { target_id: message, message: 'hi' } }, 'collaboration'],
    [{ method: 'POST', path: `/v1/contacts/requests/${requestId}/accept` }, 'collaboration'],
    [{ method: 'POST', path: `/v1/contacts/requests/${requestId}/reject` }, 'collaboration'],
    [{ method: 'POST', path: `/v1/contacts/requests/${requestId}/cancel` }, 'collaboration'],
    [{ method: 'PATCH', path: `/v1/contacts/${other}`, body: { remark: '同事' } }, 'collaboration'],
    [{ method: 'PATCH', path: `/v1/contacts/${other}`, body: { remark: '' } }, 'collaboration'],
    [{ method: 'PATCH', path: '/v1/contacts', body: { user_ids: [message, other], remark: '同事' } }, 'collaboration'],
    [{ method: 'PATCH', path: '/v1/contacts', body: { user_ids: [message], remark: '' } }, 'collaboration'],
    [{ method: 'DELETE', path: `/v1/contacts/${other}` }, 'collaboration'],
    [{ method: 'PUT', path: `/v1/contacts/blocks/${other}` }, 'collaboration'],
    [{ method: 'DELETE', path: `/v1/contacts/blocks/${other}` }, 'collaboration'],
    [{ method: 'POST', path: '/v1/stickers/favorites', body: { file_id: other } }, 'collaboration'],
    [{ method: 'DELETE', path: `/v1/stickers/favorites/${other}` }, 'collaboration'],
    [{ method: 'GET', path: '/v1/sync', query: { since: 'tok', limit: '50' } }, 'realtime'],
  ];
  for (const [input, service] of cases) {
    assert.equal(validateChatRequest(input).service, service);
  }
});

test('chat policy rejects arbitrary, internal, encoded, and malformed paths', () => {
  for (const path of [
    '/v1/users/me', '/v1/rooms', '/v1/contacts', '/v1/contacts/requests', '/internal/v1/sync',
    `/v1/rooms/${room}/../x`, `/v1/rooms/${room}%2fmembers`, '/v1/rooms//members', '/v1/sync?since=x',
    'http://example.test/v1/sync', '/health/ready', '/v1/rooms/not-a-snowflake/members',
    '/v1/users/by-username/%2e%2e', '/v1/rooms/../../v1/sync',
    `/v1/rooms/${room}/pin`, '/v1/file-grants', `/v1/files/${room}`, `/v1/contacts/${other}/blocks`,
    `/v1/rooms/${room}/members/${other}/roles`, `/v1/rooms/${room}/owner-transfer/extra`,
  ]) {
    assert.throws(() => validateChatRequest({ method: 'GET', path }), { code: 'invalid_request' }, path);
  }
  assert.throws(() => validateChatRequest({ method: 'GET', path: '/v1/sync', extra: true }), { code: 'invalid_request' });
  assert.throws(() => validateChatRequest({ method: 'POST', path: '/v1/sync' }), { code: 'invalid_request' });
  assert.throws(() => validateChatRequest({ method: 'GET', path: `/v1/rooms/${room}/messages`, body: {} }), { code: 'invalid_request' });
  assert.throws(() => validateChatRequest({ method: 'GET', path: '/v1/contacts/requests' }), { code: 'invalid_request' });
  assert.throws(() => validateChatRequest({ method: 'GET', path: `/v1/contacts/blocks/${other}` }), { code: 'invalid_request' });
  assert.throws(() => validateChatRequest({ method: 'POST', path: '/v1/file-grants', body: { items: [] } }), { code: 'invalid_request' });
  assert.throws(() => validateChatRequest({ method: 'GET', path: '/internal/v1/users/batch' }), { code: 'invalid_request' });
  assert.throws(() => validateChatRequest({ method: 'GET', path: '/v1/stickers/favorites' }), { code: 'invalid_request' });
  for (const input of [
    { method: 'POST', path: `/v1/conversations/${room}`, body: { pinned: true } },
    { method: 'PUT', path: `/v1/conversations/${room}`, body: { pinned: true } },
    { method: 'GET', path: `/v1/conversations/${room}` },
    { method: 'DELETE', path: `/v1/conversations/${room}` },
    { method: 'PUT', path: `/v1/rooms/${room}/pin`, body: { pinned: true } },
    { method: 'PATCH', path: `/v1/rooms/${room}/pin`, body: { pinned: true } },
    { method: 'PATCH', path: `/v1/conversations/${room}`, body: { pinned: true, extra: 1 } },
    { method: 'PATCH', path: `/v1/conversations/${room}`, body: { pinned: 'true' } },
    { method: 'PATCH', path: `/v1/conversations/${room}`, body: { pinned: 1 } },
    { method: 'PATCH', path: `/v1/conversations/${room}`, body: {} },
    { method: 'PATCH', path: `/v1/conversations/${room}`, query: { expected_epoch: '1' }, body: { pinned: true } },
    { method: 'PATCH', path: `/v1/conversations/${legacyUuid}`, body: { pinned: true } },
    { method: 'PATCH', path: `/v1/conversations/${room}/pins`, body: { pinned: true } },
    { method: 'PUT', path: `/v1/rooms/${room}/read`, body: { target: 'sequence', last_read_seq: 1 } },
    { method: 'POST', path: `/v1/conversations/${room}/read`, body: { target: 'all' } },
    { method: 'PUT', path: `/v1/conversations/${room}/read`, body: {} },
    { method: 'PUT', path: `/v1/conversations/${room}/read`, body: { target: 'sequence' } },
    { method: 'PUT', path: `/v1/conversations/${room}/read`, body: { target: 'sequence', last_read_seq: -1 } },
    { method: 'PUT', path: `/v1/conversations/${room}/read`, body: { target: 'all', last_read_seq: 1 } },
    { method: 'PUT', path: `/v1/conversations/${room}/read`, body: { target: 'messages', message_ids: [] } },
    { method: 'PUT', path: `/v1/conversations/${room}/read`, body: { target: 'messages', message_ids: [message, message] } },
    { method: 'PUT', path: `/v1/conversations/${room}/read`, body: { target: 'bogus' } },
  ]) {
    assert.throws(() => validateChatRequest(input), { code: 'invalid_request' },
      `${input.method} ${input.path}`);
  }
});

test('chat policy rejects UUID, zero, leading-zero, signed, and out-of-range path IDs', () => {
  for (const path of [
    `/v1/users/${legacyUuid}`,
    `/v1/rooms/${legacyUuid}/members`,
    `/v1/rooms/${legacyUuid}/messages/${message}/recall`,
    '/v1/users/0', '/v1/users/00', '/v1/rooms/01/members', '/v1/rooms/-1/members',
    '/v1/rooms/+1/messages', '/v1/rooms/9223372036854775808/members',
    '/v1/rooms/9999999999999999999/members', '/v1/rooms/ 1/members',
    `/v1/rooms/${room}/members/${legacyUuid}`,
    `/v1/contacts/${legacyUuid}`, `/v1/contacts/blocks/${legacyUuid}`,
    `/v1/contacts/requests/${legacyUuid}/accept`,
    `/v1/rooms/${legacyUuid}/owner-transfer`, `/v1/rooms/${legacyUuid}/mute-all`,
  ]) {
    assert.throws(() => validateChatRequest({ method: 'GET', path }), { code: 'invalid_request' }, path);
  }
  assert.throws(() => validateChatRequest({
    method: 'DELETE', path: `/v1/rooms/${room}/members/${legacyUuid}`, query: { expected_epoch: '1' },
  }), { code: 'invalid_request' });
  assert.equal(validateChatRequest({ method: 'GET', path: '/v1/users/9223372036854775807' }).service, 'identity');
  assert.equal(validateChatRequest({ method: 'POST', path: `/v1/contacts/requests/${requestId}/accept` }).service, 'collaboration');
});

test('chat policy validates query whitelist, ranges, required queries and message mode exclusivity', () => {
  const path = `/v1/rooms/${room}/messages`;
  for (const query of [{ unknown: '1' }, { limit: '0' }, { limit: '101' }, { limit: '1.5' },
    { after_change: '1', before_seq: '1' }, { cursor: 'x' }]) {
    assert.throws(() => validateChatRequest({ method: 'GET', path, query }), { code: 'invalid_request' });
  }
  assert.equal(validateChatRequest({ method: 'GET', path, query: { before_seq: '2', limit: '100' } }).queryString, 'before_seq=2&limit=100');
  assert.throws(() => validateChatRequest({ method: 'GET', path: '/v1/sync', query: { since: 'x', limit: '101' } }), { code: 'invalid_request' });
  assert.throws(() => validateChatRequest({ method: 'GET', path: '/v1/sync', query: { since: '\u0000' } }), { code: 'invalid_request' });

  for (const query of [undefined, {}, { expected_epoch: '0' }, { expected_epoch: 'x' }, { expected_epoch: '1', extra: '1' }]) {
    assert.throws(() => validateChatRequest({
      method: 'DELETE', path: `/v1/rooms/${room}/members/${other}`, ...(query ? { query } : {}),
    }), { code: 'invalid_request' });
  }
  assert.equal(validateChatRequest({
    method: 'DELETE', path: `/v1/rooms/${room}/members/${other}`, query: { expected_epoch: '3' },
  }).queryString, 'expected_epoch=3');

  for (const query of [undefined, {}, { expected_acl_version: '0' }, { expected_acl_version: '1', expected_epoch: '1' }]) {
    assert.throws(() => validateChatRequest({
      method: 'DELETE', path: `/v1/rooms/${room}`, ...(query ? { query } : {}),
    }), { code: 'invalid_request' });
  }
  assert.equal(validateChatRequest({
    method: 'DELETE', path: `/v1/rooms/${room}`, query: { expected_acl_version: '4' },
  }).queryString, 'expected_acl_version=4');
});

test('chat policy bounds request bodies and enforces exact G2 body schemas', () => {
  const path = `/v1/rooms/${room}/messages`;
  assert.throws(() => validateChatRequest({ method: 'POST', path }), { code: 'invalid_request' });
  assert.throws(() => validateChatRequest({ method: 'POST', path, body: [] }), { code: 'invalid_request' });
  assert.throws(() => validateChatRequest({ method: 'POST', path, body: { content: 'x'.repeat(CHAT_MAX_REQUEST_BYTES) } }), { code: 'invalid_request' });
  const forwarded = validateChatRequest({
    method: 'POST', path, body: { client_msg_id: 'client-1', content_type: 'text/plain', content: 'hi' },
  });
  assert.equal(forwarded.body.content, 'hi');
  assert.equal(forwarded.body.client_msg_id, 'client-1');
  for (const body of [
    { client_msg_id: 'client-1', content_type: 'text/html', content: 'hi' },
    { client_msg_id: 'client-1', content_type: 'text/plain', content: 'hi', extra: 1 },
    { client_msg_id: 'bad id', content_type: 'text/plain', content: 'hi' },
    { client_msg_id: 'client-1', content_type: 'text/plain', content: 'x'.repeat(65537) },
  ]) {
    assert.throws(() => validateChatRequest({ method: 'POST', path, body }), { code: 'invalid_request' }, JSON.stringify(body).slice(0, 80));
  }
  const escapedContent = '\u0001'.repeat(65536);
  assert.equal(validateChatRequest({
    method: 'POST', path, body: { client_msg_id: 'client-1', content_type: 'text/plain', content: escapedContent },
  }).body.content, escapedContent);
  const fileContent = JSON.stringify({ file_id: other });
  for (const contentType of ['image', 'file', 'sticker']) {
    assert.ok(validateChatRequest({
      method: 'POST', path,
      body: { client_msg_id: 'client-1', content_type: contentType, content: fileContent },
    }));
  }
  for (const badContent of [
    JSON.stringify({ file_id: other, name: 'x.png' }),
    `{"file_id": "${other}"}`,
    JSON.stringify({ file_id: Number(other) }),
    '{}',
  ]) {
    assert.throws(() => validateChatRequest({
      method: 'POST', path,
      body: { client_msg_id: 'client-1', content_type: 'image', content: badContent },
    }), { code: 'invalid_request' });
  }

  const roomsPath = '/v1/rooms';
  for (const body of [
    { type: 'direct', member_ids: [] },
    { type: 'direct', member_ids: [room, other] },
    { type: 'direct', member_ids: [room], name: 'x' },
    { type: 'direct', member_ids: [room, room] },
    { type: 'group', name: '', member_ids: [other] },
    { type: 'group', name: 'x'.repeat(61), member_ids: [other] },
    { type: 'group', name: 'x'.repeat(60), member_ids: [] },
    { type: 'group', name: 'Team', member_ids: Array.from({ length: 500 }, () => other) },
    { type: 'group', name: 'Team', member_ids: [other], extra: true },
    { type: 'channel', name: 'Team', member_ids: [other] },
  ]) {
    assert.throws(() => validateChatRequest({ method: 'POST', path: roomsPath, body }), { code: 'invalid_request' }, JSON.stringify(body).slice(0, 80));
  }
  assert.ok(validateChatRequest({ method: 'POST', path: roomsPath, body: { type: 'group', name: 'x'.repeat(60), member_ids: [other] } }));

  const rolePath = `/v1/rooms/${room}/members/${other}/role`;
  for (const body of [
    { expected_epoch: 1, role: 'owner' }, { expected_epoch: 0, role: 'admin' },
    { expected_epoch: 1, role: 'admin', extra: 1 }, { expected_epoch: '1', role: 'admin' }, { role: 'admin' },
  ]) {
    assert.throws(() => validateChatRequest({ method: 'PATCH', path: rolePath, body }), { code: 'invalid_request' });
  }
  assert.ok(validateChatRequest({ method: 'PATCH', path: rolePath, body: { expected_epoch: 1, role: 'admin' } }));

  const mutePath = `/v1/rooms/${room}/members/${other}`;
  for (const body of [
    { expected_epoch: 1, muted_until: 'tomorrow' }, { expected_epoch: 1 },
    { expected_epoch: 1, muted_until: null, extra: 1 }, { expected_epoch: -1, muted_until: null },
  ]) {
    assert.throws(() => validateChatRequest({ method: 'PATCH', path: mutePath, body }), { code: 'invalid_request' });
  }
  assert.ok(validateChatRequest({ method: 'PATCH', path: mutePath, body: { expected_epoch: 1, muted_until: null } }));

  const roomPath = `/v1/rooms/${room}`;
  for (const body of [
    { expected_profile_version: 1 }, { expected_profile_version: 0, name: 'x' },
    { expected_profile_version: 1, name: '' }, { expected_profile_version: 1, name: 'x'.repeat(61) },
    { expected_profile_version: 1, announcement: 'x'.repeat(501) },
    { expected_profile_version: 1, name: 'x', extra: 1 }, { name: 'x' },
  ]) {
    assert.throws(() => validateChatRequest({ method: 'PATCH', path: roomPath, body }), { code: 'invalid_request' }, JSON.stringify(body).slice(0, 80));
  }
  assert.ok(validateChatRequest({ method: 'PATCH', path: roomPath, body: { expected_profile_version: 1, name: 'x', announcement: '' } }));
  assert.ok(validateChatRequest({ method: 'PATCH', path: roomPath, body: { expected_profile_version: 1, announcement: 'x'.repeat(500) } }));
  assert.ok(validateChatRequest({
    method: 'PATCH', path: roomPath,
    body: { expected_profile_version: 1, avatar_file_id: other },
  }));
  assert.ok(validateChatRequest({
    method: 'PATCH', path: roomPath,
    body: { expected_profile_version: 1, avatar_file_id: null },
  }));
  assert.throws(() => validateChatRequest({
    method: 'PATCH', path: roomPath,
    body: { expected_profile_version: 1, avatar_file_id: legacyUuid },
  }), { code: 'invalid_request' });

  for (const [method, suffix, body] of [
    ['POST', '/owner-transfer', { target_user_id: other, expected_acl_version: 1 }],
    ['PUT', '/mute-all', { mute_all: false, expected_acl_version: 1 }],
  ]) {
    assert.ok(validateChatRequest({ method, path: `/v1/rooms/${room}${suffix}`, body }));
    assert.throws(() => validateChatRequest({ method, path: `/v1/rooms/${room}${suffix}`, body: { ...body, extra: 1 } }), { code: 'invalid_request' });
    assert.throws(() => validateChatRequest({ method, path: `/v1/rooms/${room}${suffix}`, body: { ...body, expected_acl_version: 0 } }), { code: 'invalid_request' });
  }
  assert.throws(() => validateChatRequest({
    method: 'PUT', path: `/v1/rooms/${room}/mute-all`, body: { mute_all: 'yes', expected_acl_version: 1 },
  }), { code: 'invalid_request' });
  assert.throws(() => validateChatRequest({
    method: 'POST', path: `/v1/rooms/${room}/owner-transfer`, body: { target_user_id: other },
  }), { code: 'invalid_request' });

  for (const body of [
    { target_id: message, message: 'x'.repeat(201) }, { target_id: other, message: 7 },
    { target_id: other, extra: true }, { target_id: legacyUuid },
  ]) {
    assert.throws(() => validateChatRequest({ method: 'POST', path: '/v1/contacts/requests', body }), { code: 'invalid_request' });
  }
  assert.ok(validateChatRequest({ method: 'POST', path: '/v1/contacts/requests', body: { target_id: other, message: 'x'.repeat(200) } }));
  assert.ok(validateChatRequest({ method: 'POST', path: '/v1/contacts/requests', body: { target_id: other, message: '' } }));

  for (const body of [{ remark: 'x'.repeat(61) }, { remark: 7 }, {}, { remark: '', extra: 1 }]) {
    assert.throws(() => validateChatRequest({ method: 'PATCH', path: `/v1/contacts/${other}`, body }), { code: 'invalid_request' });
  }
  assert.ok(validateChatRequest({ method: 'PATCH', path: `/v1/contacts/${other}`, body: { remark: 'x'.repeat(60) } }));
  assert.ok(validateChatRequest({ method: 'PATCH', path: `/v1/contacts/${other}`, body: { remark: '' } }));
  const batchIds = id => String(9007199254740993001n + BigInt(id));
  for (const body of [
    { user_ids: [], remark: '' },
    { user_ids: [other, other], remark: '' },
    { user_ids: [legacyUuid], remark: '' },
    { user_ids: ['0'], remark: '' },
    { user_ids: [other], remark: 'x'.repeat(61) },
    { user_ids: [other], remark: '😀'.repeat(61) },
    { user_ids: [other], remark: 7 },
    { user_ids: [other], remark: '', extra: 1 },
    { user_ids: [other] },
    { remark: 'x' },
  ]) {
    assert.throws(() => validateChatRequest({ method: 'PATCH', path: '/v1/contacts', body }), { code: 'invalid_request' },
      JSON.stringify(body));
  }
  assert.ok(validateChatRequest({
    method: 'PATCH', path: '/v1/contacts', body: { user_ids: [other], remark: '😀'.repeat(60) } },
  ));
  assert.ok(validateChatRequest({
    method: 'PATCH', path: '/v1/contacts',
    body: { user_ids: Array.from({ length: 100 }, (_, index) => batchIds(index)), remark: '' },
  }));
  assert.throws(() => validateChatRequest({
    method: 'PATCH', path: '/v1/contacts',
    body: { user_ids: Array.from({ length: 101 }, (_, index) => batchIds(index)), remark: '' },
  }), { code: 'invalid_request' });
  // The renderer allowlist is for batch remark only; admin import and other methods stay closed.
  assert.throws(() => validateChatRequest({ method: 'POST', path: '/v1/contacts', body: { user_ids: [other], remark: '' } }), { code: 'invalid_request' });
  assert.throws(() => validateChatRequest({ method: 'DELETE', path: '/v1/contacts' }), { code: 'invalid_request' });
  assert.throws(() => validateChatRequest({ method: 'POST', path: '/v1/contacts/import', body: { user_ids: [other] } }), { code: 'invalid_request' });
  assert.throws(() => validateChatRequest({ method: 'PATCH', path: '/v1/contacts/import', body: { user_ids: [other], remark: '' } }), { code: 'invalid_request' });
  assert.throws(() => validateChatRequest({
    method: 'PUT', path: `/v1/contacts/blocks/${other}`, body: {},
  }), { code: 'invalid_request' });
  assert.throws(() => validateChatRequest({
    method: 'POST', path: `/v1/contacts/requests/${requestId}/accept`, body: {},
  }), { code: 'invalid_request' });

  assert.ok(validateChatRequest({
    method: 'POST', path: '/v1/stickers/favorites', body: { file_id: other },
  }));
  assert.ok(validateChatRequest({
    method: 'POST', path: '/v1/stickers/favorites', body: { file_id: other, source_message_id: message },
  }));
  assert.ok(validateChatRequest({
    method: 'DELETE', path: `/v1/stickers/favorites/${other}`,
  }));
  for (const body of [
    {}, { file_id: legacyUuid }, { file_id: other, source_message_id: other, extra: 1 },
    { file_id: Number(other) }, { file_id: other, source_message_id: '01' },
  ]) {
    assert.throws(() => validateChatRequest({
      method: 'POST', path: '/v1/stickers/favorites', body,
    }), { code: 'invalid_request' }, JSON.stringify(body).slice(0, 80));
  }
  for (const route of [
    { method: 'GET', path: '/v1/stickers/favorites' },
    { method: 'POST', path: `/v1/stickers/favorites/${other}`, body: {} },
    { method: 'DELETE', path: '/v1/stickers/favorites/' },
    { method: 'DELETE', path: `/v1/stickers/favorites/${legacyUuid}` },
  ]) {
    assert.throws(() => validateChatRequest(route), { code: 'invalid_request' }, JSON.stringify(route));
  }
});

test('chat policy projects only stable errors and bounded transport failures', () => {
  assert.deepEqual(chatError(403, JSON.stringify({ error: { code: 'muted', message: 'Muted', request_id: 'r' } })), {
    code: 'muted', message: 'Muted', request_id: 'r', status: 403,
  });
  assert.equal(chatError(409, JSON.stringify({ error: { code: 'reset_required', message: 'reset', reset_scope: 'room' } })).reset_scope, 'room');
  assert.equal(chatError(409, JSON.stringify({
    error: { code: 'message_in_progress', message: 'in progress', retryable: true },
  })).retryable, true);
  assert.equal(chatError(403, JSON.stringify({
    error: { code: 'muted', message: 'Muted', retryable: false },
  })).retryable, false);
  assert.equal(Object.hasOwn(chatError(403, JSON.stringify({
    error: { code: 'muted', message: 'Muted' },
  })), 'retryable'), false);
  assert.deepEqual(chatError(500, '<html>secret</html>'), {
    code: 'dependency_unavailable', message: '服务暂时不可用。', status: 500,
  });
  assert.equal(chatError(400, 'not json').code, 'http_error');
  assert.equal(chatTransportError('timeout').code, 'timeout');
  assert.equal(chatTransportError('response_too_large').code, 'invalid_response');
  assert.equal(chatError(403, JSON.stringify({ error: { code: 'friend_request_unavailable', message: 'unavailable' } })).code, 'friend_request_unavailable');
  const tooLarge = chatError(502, JSON.stringify({
    error: { code: 'sync_response_too_large', message: 'sync response too large' },
  }));
  assert.equal(tooLarge.code, 'sync_response_too_large');
  assert.equal(tooLarge.status, 502);
  assert.deepEqual(chatError(500, JSON.stringify({ error: { code: 'dependency_unavailable', message: 'failed' } })).code,
    'dependency_unavailable', 'other 5xx errors never become the oversized-page fallback');
});

test('chat transport applies route target and rejects oversized responses without retry', async test => {
  let calls = 0;
  const server = http.createServer((request, response) => {
    calls += 1;
    if (request.url === '/v1/sync?limit=1') {
      response.setHeader('Content-Type', 'application/json');
      response.end('{"token":"v5.t","control":{"items":[],"has_more":false},"rooms":{"items":[],"has_more":false},"contacts":{"items":[],"has_more":false},"friend_requests":{"items":[],"has_more":false},"blocks":{"items":[],"has_more":false},"sticker_favorites":{"items":[],"has_more":false}}');
      return;
    }
    if (request.url === '/v1/sync') {
      response.setHeader('Content-Type', 'application/json');
      response.end(JSON.stringify({ padding: 'x'.repeat(2 * 1024 * 1024 + 100) }));
      return;
    }
    if (request.url === `/v1/contacts/${other}` && request.method === 'DELETE') {
      response.statusCode = 204;
      response.end();
      return;
    }
    response.statusCode = 404;
    response.end('{}');
  });
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  test.after(() => new Promise(resolve => { server.closeAllConnections(); server.close(resolve); }));
  const endpoint = `http://127.0.0.1:${server.address().port}`;
  const endpoints = { identity: endpoint, collaboration: endpoint, realtime: endpoint };
  const ok = await chatRequest(endpoints, { method: 'GET', path: '/v1/sync', query: { limit: '1' } }, 'token');
  assert.equal(ok.ok, true);
  assert.equal(ok.data.token, 'v5.t');
  const removed = await chatRequest(endpoints, { method: 'DELETE', path: `/v1/contacts/${other}` }, 'token');
  assert.equal(removed.ok, true);
  assert.equal(removed.data, null);
  const callsBefore = calls;
  const tooLarge = await sendChatRequest(endpoints, validateChatRequest({ method: 'GET', path: '/v1/sync' }), 'token');
  assert.equal(tooLarge.ok, false);
  assert.equal(tooLarge.error.code, 'invalid_response');
  assert.equal(calls, callsBefore + 1);
  const missing = await chatRequest(endpoints, { method: 'GET', path: '/v1/users/by-username/Alice' }, 'token');
  assert.equal(missing.ok, false);
  assert.equal(missing.error.status, 404);
  await assert.rejects(
    chatRequest(endpoints, { method: 'PATCH', path: `/v1/conversations/${room}`, body: { pinned: 'yes' } }, 'token'),
    { code: 'invalid_request' },
  );
});
