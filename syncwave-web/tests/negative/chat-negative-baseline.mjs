// Intentional wrong expectations. This file is NOT part of `pnpm test` and is
// expected to exit 1 when the pure client rules are correct.
// Storage-failure negative coverage runs in the real Electron boundary (S6 E2E).
import assert from 'node:assert/strict';
import {
  applyHistoryPage, applyMessageCreated, applyMessageUpdated, emptyRoomMessages,
} from '../../src/features/chat/model/messages.ts';
import {
  applyPendingAck,
  beginPendingRetry,
  createPending,
  createPendingSession,
  markPendingFailed,
  pendingForRoom,
} from '../../src/features/chat/model/pending.ts';
import { appendRecoveryFrame, emptyRecoveryBuffer } from '../../src/features/chat/model/recovery-buffer.ts';
import { message, pendingAck, pendingInput, room, account } from './fixtures.mjs';

const cases = [
  ['late REST must not replace a newer WS tombstone', () => {
    const current = applyHistoryPage(emptyRoomMessages(), {
      items: [message('m1', 1, 2, { content: '', recalled_at: '2026-12-16T00:00:01Z', recalled_by: account })],
      has_more: false, next_before_seq: null,
    }, 'replace');
    const late = applyHistoryPage(current, {
      items: [message('m1', 1, 1, { content: 'stale' })], has_more: false, next_before_seq: null,
    }, 'older');
    assert.equal(late.byId.m1.version, 1);
  }],
  ['tombstone must not keep old content', () => {
    const loaded = applyHistoryPage(emptyRoomMessages(), {
      items: [message('m1', 1)], has_more: false, next_before_seq: null,
    }, 'replace');
    const updated = applyMessageUpdated(loaded, {
      message_id: 'm1', room_id: room, room_seq: 1, message_version: 2, change_cursor: 2,
      room_acl_version: 1, recalled_at: '2026-12-16T00:00:02Z', recalled_by: account,
    });
    assert.equal(updated.data.byId.m1.content, 'stale');
  }],
  ['duplicate message frame must append a second entity', () => {
    const loaded = applyHistoryPage(emptyRoomMessages(), {
      items: [message('m1', 1)], has_more: false, next_before_seq: null,
    }, 'replace');
    const frame = {
      message_id: 'm2', room_id: room, room_seq: 2, sender_id: account,
      client_msg_id: 'client-m2', message_version: 1,
      content_type: 'text/plain', content: 'duplicate', created_at: '2026-12-16T00:00:00Z',
      room_acl_version: 1,
    };
    const once = applyMessageCreated(loaded, frame);
    const twice = applyMessageCreated(once, frame);
    assert.equal(twice.orderedIds.length, 3);
  }],
  ['ACK must not overwrite the pending content', () => {
    let state = createPending(createPendingSession(account, 1), 1, pendingInput);
    state = applyPendingAck(state, 1, room, 'client-1', pendingAck);
    assert.equal(pendingForRoom(state, room)[0].content, 'ack-body');
  }],
  ['old account generation must not write into the new session', () => {
    const state = createPending(createPendingSession(account, 2), 1, pendingInput);
    assert.equal(Object.keys(state.records).length, 1);
  }],
  ['overflowed recovery buffer must keep accepting frames', () => {
    let buffer = emptyRecoveryBuffer();
    for (let index = 0; index < 256; index += 1) {
      buffer = appendRecoveryFrame(buffer, { connectionId: 'connection-1', frame: `${index}`, at: 0 }).buffer;
    }
    assert.equal(appendRecoveryFrame(buffer, { connectionId: 'connection-1', frame: '257', at: 0 }).overflow, null);
  }],
  ['permission failure must be auto-retried', () => {
    let state = createPending(createPendingSession(account, 1), 1, pendingInput);
    state = markPendingFailed(state, 1, room, 'client-1', 'muted', 'Muted');
    state = beginPendingRetry(state, 1, room, 'client-1');
    assert.equal(pendingForRoom(state, room)[0].status, 'sending');
  }],
];

let failed = 0;
let unexpectedlyPassed = 0;
for (const [name, run] of cases) {
  try {
    run();
    unexpectedlyPassed += 1;
    console.error(`UNEXPECTED PASS: ${name}`);
  } catch {
    failed += 1;
    console.log(`expected failure: ${name}`);
  }
}
console.log(`negative baseline cases=${cases.length} failed=${failed} unexpected_passes=${unexpectedlyPassed}`);
process.exitCode = 1;
