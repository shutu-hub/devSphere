import test from 'node:test';
import assert from 'node:assert/strict';
import {
  applyPendingAck,
  beginPendingRetry,
  createPending,
  createPendingSession,
  isRetryableSendFailure,
  markPendingFailed,
  markPendingUnknown,
  pendingForRoom,
  reconcilePendingOfficial,
  recoverPending,
  removePending,
} from '../src/features/chat/model/pending.ts';

const account = '9007199254740993001';
const otherAccount = '9007199254740993009';
const room = '9007199254740993002';
const client = 'client-1';
const messageId = '9007199254740993003';
const createdAt = '2026-12-16T00:00:00Z';
// Current PendingAck: acceptance identity only, never a room_seq.
const ack = { messageId, createdAt };

function session(generation = 1) {
  return createPendingSession(account, generation);
}

function official(overrides = {}) {
  return { room_id: room, client_msg_id: client, sender_id: account, message_id: messageId, ...overrides };
}

test('a terminal server failure replaces queue acceptance without allowing a resend', () => {
  const created = createPending(session(1), 1, { roomId: room, clientMsgId: client, content: 'hi', createdAt });
  const acked = applyPendingAck(created, 1, room, client, ack);
  const failed = markPendingFailed(acked, 1, room, client, 'room_seq_conflict', '未能写入', true);
  assert.equal(pendingForRoom(failed, room)[0].status, 'failed');
  assert.equal(pendingForRoom(failed, room)[0].errorCode, 'room_seq_conflict');
  assert.equal(beginPendingRetry(failed, 1, room, client), failed);
});

test('pending is keyed by account/room/client and created before a send attempt', () => {
  const state = session(1);
  const created = createPending(state, 1, {
    roomId: room, clientMsgId: client, content: 'hi', createdAt,
  });
  assert.equal(Object.keys(created.records).length, 1);
  assert.equal(pendingForRoom(created, room)[0].content, 'hi');
  assert.equal(pendingForRoom(created, room)[0].status, 'sending');
  const duplicate = createPending(created, 1, {
    roomId: room, clientMsgId: client, content: 'changed', createdAt: '2026-12-16T00:00:01Z',
  });
  assert.equal(pendingForRoom(duplicate, room)[0].content, 'hi');
});

test('current ACK records acceptance but keeps the pending record until the official message arrives', () => {
  const created = createPending(session(1), 1, {
    roomId: room, clientMsgId: client, content: 'hi', createdAt,
  });
  const acked = applyPendingAck(created, 1, room, client, ack);
  assert.equal(pendingForRoom(acked, room)[0].status, 'acked');
  assert.deepEqual(pendingForRoom(acked, room)[0].ack, ack);
  assert.equal(Object.hasOwn(pendingForRoom(acked, room)[0].ack, 'roomSeq'), false);
  assert.equal(pendingForRoom(acked, room)[0].content, 'hi');
  const duplicate = applyPendingAck(acked, 1, room, client, ack);
  assert.deepEqual(pendingForRoom(duplicate, room)[0].ack, ack);
  const conflicting = applyPendingAck(acked, 1, room, client, { ...ack, messageId: '9007199254740993004' });
  assert.deepEqual(pendingForRoom(conflicting, room)[0].ack, ack);

  const matched = reconcilePendingOfficial(acked, 1, official());
  assert.equal(Object.keys(matched.records).length, 0, 'official message reconciles by client_msg_id and message_id');
  const wrongId = reconcilePendingOfficial(acked, 1, official({ message_id: '9007199254740993004' }));
  assert.equal(Object.keys(wrongId.records).length, 1, 'an identity mismatch never drops the pending record');
  const partial = applyPendingAck(acked, 1, room, client, ack);
  assert.equal(Object.keys(partial.records).length, 1);
});

test('official message arriving before the ACK reconciles without recreating the pending record', () => {
  const created = createPending(session(1), 1, {
    roomId: room, clientMsgId: client, content: 'hi', createdAt,
  });
  const beforeAck = reconcilePendingOfficial(created, 1, official());
  assert.equal(Object.keys(beforeAck.records).length, 0);
  const lateAck = applyPendingAck(beforeAck, 1, room, client, ack);
  assert.equal(Object.keys(lateAck.records).length, 0);
  assert.equal(pendingForRoom(lateAck, room).length, 0);

  // An official message from another sender or room never reconciles the record.
  const otherSender = reconcilePendingOfficial(created, 1, official({ sender_id: otherAccount }));
  assert.equal(Object.keys(otherSender.records).length, 1);
  const otherRoom = reconcilePendingOfficial(created, 1, official({ room_id: '9007199254740993005' }));
  assert.equal(Object.keys(otherRoom.records).length, 1);
});

test('retryable send results stay unknown with the same id/content; permanent 4xx stays failed', () => {
  for (const [code, status, retryable] of [
    ['message_in_progress', 409, true],
    ['message_queue_unavailable', 503, true],
    ['message_state_unavailable', 503, true],
    ['dependency_unavailable', 503, true],
    ['network_error', 0, true],
    ['timeout', 0, true],
    ['message_in_progress', 409, undefined],
    ['dependency_unavailable', 400, true],
  ]) {
    assert.equal(isRetryableSendFailure({ code, status, ...(retryable !== undefined ? { retryable } : {}) }), true, `${code}/${status}/${retryable}`);
  }
  for (const [code, status, retryable] of [
    ['message_conflict', 409, false],
    ['muted', 403, false],
    ['mute_all_active', 403, undefined],
    ['invalid_request', 400, undefined],
    ['invalid_content', 400, undefined],
    ['not_room_member', 403, undefined],
    ['room_not_found', 404, undefined],
    ['message_in_progress', 409, false],
    ['dependency_unavailable', 503, false],
  ]) {
    assert.equal(isRetryableSendFailure({ code, status, ...(retryable !== undefined ? { retryable } : {}) }), false, `${code}/${status}/${retryable}`);
  }

  const created = createPending(session(1), 1, {
    roomId: room, clientMsgId: client, content: 'hi', createdAt,
  });
  const unknown = markPendingUnknown(created, 1, room, client, 'message_in_progress', '消息仍在处理中。');
  assert.equal(pendingForRoom(unknown, room)[0].status, 'unknown');
  assert.equal(pendingForRoom(unknown, room)[0].clientMsgId, client);
  assert.equal(pendingForRoom(unknown, room)[0].content, 'hi');
  const retried = beginPendingRetry(unknown, 1, room, client);
  assert.equal(pendingForRoom(retried, room)[0].status, 'sending');
  assert.equal(pendingForRoom(retried, room)[0].clientMsgId, client);
  assert.equal(pendingForRoom(retried, room)[0].content, 'hi');

  const failed = markPendingFailed(created, 1, room, client, 'muted', 'Muted');
  assert.equal(pendingForRoom(failed, room)[0].status, 'failed');
  assert.equal(beginPendingRetry(failed, 1, room, client).records[Object.keys(failed.records)[0]].status, 'failed');
  assert.equal(removePending(failed, 1, room, client).records[Object.keys(failed.records)[0]], undefined);
  assert.ok(removePending(failed, 1, room, client));
});

test('generation and account guards isolate old callbacks', () => {
  const created = createPending(session(1), 1, {
    roomId: room, clientMsgId: client, content: 'hi', createdAt,
  });
  assert.equal(applyPendingAck(created, 2, room, client, ack), created);
  assert.equal(createPending(created, 2, {
    roomId: room, clientMsgId: 'client-2', content: 'blocked', createdAt: '2026-12-16T00:00:01Z',
  }), created);
  const officialOther = reconcilePendingOfficial(created, 1, official({ sender_id: otherAccount }));
  assert.equal(Object.keys(officialOther.records).length, 1);
  const matched = reconcilePendingOfficial(created, 1, official());
  assert.equal(Object.keys(matched.records).length, 0);
});

test('reload turns sending into unknown but keeps acked/failed facts', () => {
  const created = createPending(session(1), 1, {
    roomId: room, clientMsgId: client, content: 'hi', createdAt,
  });
  const acked = applyPendingAck(created, 1, room, client, ack);
  const recovered = recoverPending(account, 2, [
    ...Object.values(acked.records),
    { ...pendingForRoom(acked, room)[0], clientMsgId: 'client-2', status: 'failed', errorCode: 'muted' },
  ]);
  assert.equal(recovered.changed.length, 0);
  const sending = recoverPending(account, 2, [pendingForRoom(acked, room)[0]]);
  assert.equal(sending.changed.length, 0);
  const unknown = recoverPending(account, 2, [{
    ...pendingForRoom(acked, room)[0], status: 'sending', ack: null,
  }]);
  assert.equal(unknown.changed.length, 1);
  assert.equal(unknown.changed[0].status, 'unknown');
  assert.equal(unknown.state.records[Object.keys(unknown.state.records)[0]].status, 'unknown');
});

test('unreadable stored ACK shapes recover to unknown without trusting a stale identity', () => {
  const content = 'current body';
  for (const [index, ack] of [
    { messageId: 'not-an-id', createdAt },
    { messageId, createdAt, extra: true },
    null,
  ].entries()) {
    const clientMsgId = `bad-ack-${index}`;
    const recovered = recoverPending(account, 2, [{
      accountId: account, roomId: room, clientMsgId, content,
      contentType: 'text/plain', createdAt, status: 'acked', ack,
    }]);
    const record = recovered.state.records[`${room}\u0000${clientMsgId}`];
    assert.equal(record.status, 'unknown');
    assert.equal(record.errorCode, 'unconfirmed');
    assert.equal(record.ack, null);
    assert.equal(record.content, content);
    assert.equal(record.clientMsgId, clientMsgId);
    assert.equal(recovered.changed.length, 1);
  }

  const failed = recoverPending(account, 2, [{
    accountId: account, roomId: room, clientMsgId: 'failed-ack', content,
    contentType: 'text/plain', createdAt, status: 'failed', errorCode: 'muted', ack: null,
  }]);
  assert.equal(failed.changed.length, 0);
  assert.equal(failed.state.records[`${room}\u0000failed-ack`].status, 'failed');
});

test('sync reset/room removal cannot delete pending because only explicit acknowledgement paths remove it', () => {
  const created = createPending(session(1), 1, {
    roomId: room, clientMsgId: client, content: 'hi', createdAt,
  });
  assert.equal(Object.keys(created.records).length, 1);
  assert.equal(removePending(created, 1, room, client), created);
});

test('file pending content is preserved and malformed records fail closed on reload', () => {
  const fileId = '9007199254740993007';
  const content = `{"file_id":"${fileId}"}`;
  const state = createPending(session(1), 1, {
    roomId: room, clientMsgId: 'file-client', content, contentType: 'image',
    createdAt,
  });
  const record = pendingForRoom(state, room)[0];
  assert.equal(record.contentType, 'image');
  assert.equal(record.content, content);
  const retried = beginPendingRetry(markPendingUnknown(state, 1, room, 'file-client', 'network_error', 'x'), 1, room, 'file-client');
  assert.equal(pendingForRoom(retried, room)[0].contentType, 'image');
  assert.equal(pendingForRoom(retried, room)[0].content, content);

  const missingType = recoverPending(account, 2, [{
    accountId: account, roomId: room, clientMsgId: 'missing-type', content: 'hi', createdAt,
    status: 'sending', ack: null,
  }]);
  const missingTypeRecord = missingType.state.records[`${room}\u0000missing-type`];
  assert.equal(missingTypeRecord.contentType, 'text/plain');
  assert.equal(missingTypeRecord.content, '');
  assert.equal(missingTypeRecord.status, 'failed');
  assert.equal(missingTypeRecord.errorCode, 'invalid_content_type');

  const malformed = recoverPending(account, 2, [{
    accountId: account, roomId: room, clientMsgId: 'badfile', content: '{"file_id": 7}',
    contentType: 'file', createdAt, status: 'sending', ack: null,
  }]);
  const badRecord = malformed.state.records[`${room}\u0000badfile`];
  assert.equal(badRecord.status, 'failed');
  assert.equal(badRecord.errorCode, 'invalid_content');
  assert.equal(malformed.changed.length, 1);

  const unknownType = recoverPending(account, 2, [{
    accountId: account, roomId: room, clientMsgId: 'unknown', content: 'x', contentType: 'text/html',
    createdAt, status: 'sending', ack: null,
  }]);
  const unknownRecord = unknownType.state.records[`${room}\u0000unknown`];
  assert.equal(unknownRecord.status, 'failed');
  assert.equal(unknownRecord.contentType, 'text/plain');
  assert.equal(unknownRecord.content, '');
  assert.equal(unknownRecord.errorCode, 'invalid_content_type');
});
