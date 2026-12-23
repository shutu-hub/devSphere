import test from 'node:test';
import assert from 'node:assert/strict';
import {
  applyAfterChangePage,
  applyAfterSeqPage,
  applyHistoryPage,
  applyMessageCreated,
  applyMessageUpdated,
  emptyRoomMessages,
  mergeMessage,
  messageFromCreated,
  sequenceGap,
} from '../src/features/chat/model/messages.ts';

const room = '9007199254740993001';
const sender = '9007199254740993002';

function message(id, room_seq, version = 1, overrides = {}) {
  return {
    id, room_id: room, room_seq, sender_id: sender, client_msg_id: `client-${id}`,
    content_type: 'text/plain', content: `content-${id}`, version,
    recalled_at: null, recalled_by: null, created_at: '2026-12-16T00:00:00Z',
    updated_at: '2026-12-16T00:00:00Z', ...overrides,
  };
}

function created(id, room_seq, content = `content-${id}`) {
  return {
    message_id: id, room_id: room, room_seq, sender_id: sender, client_msg_id: `client-${id}`,
    message_version: 1, content_type: 'text/plain', content,
    created_at: '2026-12-16T00:00:00Z', room_acl_version: 1,
  };
}

test('history builds a contiguous window and merges by message version', () => {
  const state = applyHistoryPage(emptyRoomMessages(), {
    items: [message('m11', 11, 2), message('m10', 10)], has_more: true, next_before_seq: 10,
  }, 'replace');
  assert.deepEqual(state.orderedIds, ['m10', 'm11']);
  assert.equal(state.hasMoreOlder, true);
  assert.equal(state.nextBeforeSeq, 10);
  assert.equal(state.initialized, true);
  assert.equal(state.floorSeq, 9);
  assert.equal(state.contiguousSeq, 11);
  assert.equal(sequenceGap(state), null);

  const older = applyHistoryPage(state, {
    items: [message('m9', 9)], has_more: false, next_before_seq: null,
  }, 'older');
  assert.deepEqual(older.orderedIds, ['m9', 'm10', 'm11']);
  assert.equal(older.hasMoreOlder, false);
  assert.equal(older.nextBeforeSeq, null);
  assert.equal(older.contiguousSeq, 11);
});

test('late lower-version history cannot replace a higher-version entity', () => {
  const high = message('m10', 10, 2, { content: '', recalled_at: '2026-12-16T00:00:01Z', recalled_by: sender });
  const state = applyHistoryPage(emptyRoomMessages(), { items: [high], has_more: false, next_before_seq: null }, 'replace');
  const late = applyHistoryPage(state, {
    items: [message('m10', 10, 1, { content: 'old content' })], has_more: false, next_before_seq: null,
  }, 'older');
  assert.equal(late.byId.m10.version, 2);
  assert.equal(late.byId.m10.content, '');
  assert.equal(mergeMessage(high, message('m10', 10, 1)).version, 2);
  assert.equal(mergeMessage(high, message('m10', 10, 2, { content: 'different same version' })).content, '');
});

test('message.created extends the window but never jumps without initialization', () => {
  const initial = applyMessageCreated(emptyRoomMessages(), created('m1', 1));
  assert.equal(initial.initialized, false);
  assert.deepEqual(initial.orderedIds, []);

  const loaded = applyHistoryPage(emptyRoomMessages(), {
    items: [message('m1', 1)], has_more: true, next_before_seq: 1,
  }, 'replace');
  const next = applyMessageCreated(loaded, created('m2', 2, 'hello'));
  assert.deepEqual(next.orderedIds, ['m1', 'm2']);
  assert.equal(next.byId.m2.content, 'hello');
  assert.equal(next.byId.m2.version, 1);
  assert.equal(next.contiguousSeq, 2);
  assert.equal(sequenceGap(next), null);
});

test('room sequence detection respects join_seq and only requires visible continuity', () => {
  const empty = applyHistoryPage(emptyRoomMessages(), {
    items: [], has_more: false, next_before_seq: null,
  }, 'replace', { joinSeq: 5 });
  assert.equal(empty.floorSeq, 5);
  assert.equal(empty.contiguousSeq, 5);
  assert.equal(sequenceGap(empty), null);

  const hidden = applyMessageCreated(empty, created('m5', 5));
  assert.deepEqual(hidden.orderedIds, [], 'messages at/below join_seq are never shown');
  assert.equal(hidden.contiguousSeq, 5);
  assert.equal(sequenceGap(hidden), null);

  const first = applyMessageCreated(empty, created('m6', 6));
  assert.deepEqual(first.orderedIds, ['m6']);
  assert.equal(first.contiguousSeq, 6);
  assert.equal(sequenceGap(first), null);

  const jumped = applyMessageCreated(first, created('m8', 8));
  assert.deepEqual(jumped.orderedIds, ['m6', 'm8']);
  assert.equal(jumped.contiguousSeq, 6, 'the bound does not advance across the missing seq 7');
  assert.deepEqual(sequenceGap(jumped), { afterSeq: 6, throughSeq: 8 });
});

test('out-of-order created frames fill the hole and advance the contiguous bound only after it is filled', () => {
  const loaded = applyHistoryPage(emptyRoomMessages(), {
    items: [message('m10', 10), message('m11', 11)], has_more: true, next_before_seq: 10,
  }, 'replace');
  const jumped = applyMessageCreated(loaded, created('m13', 13));
  assert.deepEqual(jumped.orderedIds, ['m10', 'm11', 'm13']);
  assert.equal(jumped.contiguousSeq, 11);
  assert.deepEqual(sequenceGap(jumped), { afterSeq: 11, throughSeq: 13 });

  const late = applyMessageCreated(jumped, created('m12', 12));
  assert.deepEqual(late.orderedIds, ['m10', 'm11', 'm12', 'm13']);
  assert.equal(late.contiguousSeq, 13);
  assert.equal(sequenceGap(late), null);
});

test('history pages with an internal hole stop the contiguous bound at the first missing seq', () => {
  const holed = applyHistoryPage(emptyRoomMessages(), {
    items: [message('m10', 10), message('m12', 12)], has_more: true, next_before_seq: 10,
  }, 'replace');
  assert.deepEqual(holed.orderedIds, ['m10', 'm12']);
  assert.equal(holed.contiguousSeq, 10);
  assert.deepEqual(sequenceGap(holed), { afterSeq: 10, throughSeq: 12 });
});

test('after_seq catch-up merges ordered by seq/identity without downgrading versions or widening the window', () => {
  const loaded = applyHistoryPage(emptyRoomMessages(), {
    items: [message('m10', 10), message('m11', 11), message('m13', 13)], has_more: true, next_before_seq: 10,
  }, 'replace');
  assert.deepEqual(sequenceGap(loaded), { afterSeq: 11, throughSeq: 13 });

  const page = {
    items: [
      message('m12', 12),
      message('m13', 13, 2, { content: '', recalled_at: '2026-12-16T00:00:02Z', recalled_by: sender }),
      message('m2', 2, 1, { content: 'older than window' }),
    ],
  };
  const once = applyAfterSeqPage(loaded, page);
  const caughtUp = applyAfterSeqPage(once, page);
  assert.deepEqual(caughtUp.orderedIds, ['m10', 'm11', 'm12', 'm13']);
  assert.equal(caughtUp.byId.m12.room_seq, 12);
  assert.equal(caughtUp.byId.m13.version, 2);
  assert.equal(caughtUp.byId.m13.content, '');
  assert.equal(caughtUp.byId.m2.content, 'older than window');
  assert.equal(caughtUp.orderedIds.includes('m2'), false);
  assert.equal(caughtUp.contiguousSeq, 13);
  assert.equal(sequenceGap(caughtUp), null);
});

test('message.updated arriving before its create is applied once the official message arrives', () => {
  const loaded = applyHistoryPage(emptyRoomMessages(), {
    items: [message('m10', 10)], has_more: true, next_before_seq: 10,
  }, 'replace');
  const update = {
    message_id: 'm11', room_id: room, room_seq: 11, message_version: 2, change_cursor: 12,
    room_acl_version: 1, recalled_at: '2026-12-16T00:00:02Z', recalled_by: sender,
  };
  const updated = applyMessageUpdated(loaded, update);
  assert.equal(updated.missing, true);
  assert.equal(updated.data.byId.m11, undefined);
  assert.equal(updated.data.orderedIds.includes('m11'), false);

  const arrived = applyMessageCreated(updated.data, created('m11', 11, 'still here'));
  assert.equal(arrived.byId.m11.version, 2);
  assert.equal(arrived.byId.m11.content, '');
  assert.equal(arrived.byId.m11.recalled_at, '2026-12-16T00:00:02Z');
  assert.deepEqual(arrived.orderedIds, ['m10', 'm11']);
  assert.equal(Object.keys(arrived.pendingUpdates).length, 0);
  assert.equal(sequenceGap(arrived), null);
});

test('message.updated applies a tombstone to a loaded entity and reports an unknown entity', () => {
  const loaded = applyHistoryPage(emptyRoomMessages(), {
    items: [message('m1', 1)], has_more: false, next_before_seq: null,
  }, 'replace');
  const updated = applyMessageUpdated(loaded, {
    message_id: 'm1', room_id: room, room_seq: 1, message_version: 2, change_cursor: 2,
    room_acl_version: 1, recalled_at: '2026-12-16T00:00:02Z', recalled_by: sender,
  });
  assert.equal(updated.missing, false);
  assert.equal(updated.data.byId.m1.version, 2);
  assert.equal(updated.data.byId.m1.content, '');
  assert.equal(updated.data.byId.m1.recalled_at, '2026-12-16T00:00:02Z');
  const stale = applyMessageUpdated(updated.data, {
    message_id: 'm1', room_id: room, room_seq: 1, message_version: 1, change_cursor: 3,
    room_acl_version: 1, recalled_at: '2026-12-16T00:00:02Z', recalled_by: sender,
  });
  assert.equal(stale.data.byId.m1.version, 2);
  const missing = applyMessageUpdated(updated.data, {
    message_id: 'missing', room_id: room, room_seq: 2, message_version: 2, change_cursor: 4,
    room_acl_version: 1, recalled_at: '2026-12-16T00:00:02Z', recalled_by: sender,
  });
  assert.equal(missing.missing, true);
  assert.equal(missing.data.byId.missing, undefined);
  assert.equal(missing.data.orderedIds.includes('missing'), false);
  assert.ok(missing.data.pendingUpdates.missing);
});

test('after_change keeps old updates hidden until their history window is loaded', () => {
  const loaded = applyHistoryPage(emptyRoomMessages(), {
    items: [message('m10', 10), message('m11', 11)], has_more: true, next_before_seq: 10,
  }, 'replace');
  const after = applyAfterChangePage(loaded, {
    items: [message('m2', 2, 2, { content: '', recalled_at: '2026-12-16T00:00:02Z', recalled_by: sender }),
      message('m12', 12)], has_more: false, next: 'next',
  });
  assert.deepEqual(after.orderedIds, ['m10', 'm11', 'm12']);
  assert.equal(after.byId.m2.content, '');
  assert.equal(after.contiguousSeq, 12);
  const older = applyHistoryPage(after, {
    items: [message('m2', 2, 1, { content: 'stale' })], has_more: false, next_before_seq: null,
  }, 'older');
  assert.equal(older.byId.m2.content, '');
  assert.equal(older.byId.m2.version, 2);
});

test('after_change with a later persisted seq creates a gap instead of skipping earlier accepted messages', () => {
  const loaded = applyHistoryPage(emptyRoomMessages(), {
    items: [message('m10', 10), message('m11', 11)], has_more: true, next_before_seq: 10,
  }, 'replace');
  const after = applyAfterChangePage(loaded, {
    items: [message('m14', 14)], has_more: false, next: 'next',
  });
  assert.deepEqual(after.orderedIds, ['m10', 'm11', 'm14']);
  assert.equal(after.contiguousSeq, 11);
  assert.deepEqual(sequenceGap(after), { afterSeq: 11, throughSeq: 14 });
});

test('messageFromCreated maps only protocol fields and creates no unsupported content', () => {
  const mapped = messageFromCreated(created('m1', 1, 'hi'));
  assert.equal(mapped.id, 'm1');
  assert.equal(mapped.version, 1);
  assert.equal(mapped.content, 'hi');
  assert.equal(mapped.recalled_at, null);
});
