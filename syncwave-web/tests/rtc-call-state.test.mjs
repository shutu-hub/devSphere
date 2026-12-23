import test from 'node:test';
import assert from 'node:assert/strict';
import {
  applyCallEvent, applyCallSnapshot, confirmCallDeclined, emptyCalls, incomingCalls,
} from '../src/features/rtc/call-state.ts';

const now = Date.parse('2026-12-19T06:00:00Z');
const callee = '42';

function invitation(version = 1, changes = {}) {
  return { call_id: '43', room_id: '44', initiator_user_id: '45', media_kind: 'audio',
    state: 'ringing', version, room_generation: 1, created_at: new Date(now).toISOString(), ring_deadline: new Date(now + 30000).toISOString(),
    connected_at: null, ended_at: null, end_reason: null, my_seat: { state: 'invited', on_this_device: false, media_state: null },
    ...changes,
  };
}

function ids(state, at = now) {
  return incomingCalls(state, callee, at).map(entry => entry.view.call_id);
}

test('replayed or older call versions cannot reopen an omitted or ended invitation', () => {
  const first = applyCallEvent(emptyCalls(), invitation(), now);
  const omitted = applyCallSnapshot(first, first.revision, [], true, now + 100);
  assert.equal(applyCallEvent(omitted, invitation(), now + 200), omitted);
  assert.deepEqual(ids(omitted), []);
  const ended = applyCallEvent(first, invitation(3, { state: 'ended', ended_at: new Date(now).toISOString(), end_reason: 'missed' }), now + 200);
  assert.deepEqual(ids(applyCallEvent(ended, invitation(2), now + 300)), []);
});

test('a partial or delayed snapshot preserves state received after the request started', () => {
  const first = applyCallEvent(emptyCalls(), invitation(), now);
  const concurrent = applyCallEvent(first, invitation(2), now + 100);
  const lateEmpty = applyCallSnapshot(concurrent, first.revision, [], true, now + 200);
  assert.equal(lateEmpty.entries['43'].version, 2);
  assert.deepEqual(ids(lateEmpty, now + 201), ['43']);
  const partial = applyCallSnapshot(lateEmpty, lateEmpty.revision, [], false, now + 300);
  assert.deepEqual(ids(partial), ['43']);
  const complete = applyCallSnapshot(partial, partial.revision, [], true, now + 400);
  assert.deepEqual(ids(complete), []);
});

test('snapshot repairs missing invites and renews authority without extending ring deadline', () => {
  const ring = invitation(1, { ring_deadline: new Date(now + 15000).toISOString() });
  const state = applyCallSnapshot(emptyCalls(), 0, [ring], true, now);
  assert.deepEqual(ids(state), ['43']);
  const refresh = applyCallSnapshot(state, state.revision, [ring], true, now + 11000);
  assert.deepEqual(ids(refresh, now + 14999), ['43']);
  assert.deepEqual(ids(refresh, now + 15000), []);
  assert.deepEqual(ids(state, now + 12000), []);
});

test('another device accepting and the real decline receipt both remove ringing state', () => {
  const start = applyCallEvent(emptyCalls(), invitation(), now);
  const accepted = applyCallEvent(start, invitation(2, { state: 'joining', my_seat: { state: 'joining', on_this_device: false, media_state: 'connecting' } }), now);
  assert.deepEqual(ids(accepted), []);
  const declined = confirmCallDeclined(start, '43', 2, now);
  assert.deepEqual(ids(applyCallSnapshot(declined, start.revision, [invitation()], true, now + 100)), []);
  assert.deepEqual(ids(applyCallEvent(declined, invitation(), now)), []);
});
