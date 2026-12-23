import test from 'node:test';
import assert from 'node:assert/strict';
import {
  acceptAfterChangePage,
  acceptSyncPage,
  accumulateCollectionPage,
  beginAfterChangeRound,
  beginSyncRequest,
  canStartAfterChange,
  clearRoomContent,
  completeHistoryBaseline,
  emptyCollectionRound,
  emptyRoomRecovery,
  emptyRoundDone,
  emptySyncProgress,
  failSyncRequest,
  nextSyncTick,
  nextSyncLimit,
  observeRoomSummary,
  requirementSatisfied,
  resetSyncProgress,
  roundDoneFromPage,
  syncLimitFallbacks,
} from '../src/features/chat/model/sync.ts';

function pageFlags(overrides = {}) {
  return {
    token: 'v5.token',
    controlHasMore: false,
    roomsHasMore: false,
    contactsHasMore: false,
    friendRequestsHasMore: false,
    blocksHasMore: false,
    stickerFavoritesHasMore: false,
    ...overrides,
  };
}

test('sync progress treats tokens as opaque and serializes page requests', () => {
  let progress = emptySyncProgress();
  const token = '{"not":"parsed"}--$';
  const first = beginSyncRequest(progress);
  assert.ok(first);
  assert.equal(beginSyncRequest(first), null);
  progress = acceptSyncPage(first, pageFlags({ token, controlHasMore: true }));
  assert.equal(progress.token, token);
  assert.equal(progress.roundComplete, false);
  assert.equal(progress.inFlight, false);
  const failed = failSyncRequest(progress);
  assert.equal(failed.token, token);
  assert.equal(failed.inFlight, false);
  assert.equal(failed.pagesThisTick, 2);
});

test('sync page budget is four per tick and a round completes only when every segment is done', () => {
  let progress = emptySyncProgress();
  for (let index = 0; index < 4; index += 1) {
    const started = beginSyncRequest(progress);
    assert.ok(started);
    progress = acceptSyncPage(started, pageFlags({ token: `token-${index}`, controlHasMore: index < 3, roomsHasMore: index < 3 }));
  }
  assert.equal(progress.pagesThisTick, 4);
  assert.equal(beginSyncRequest(progress), null);
  const tick = nextSyncTick(progress);
  assert.equal(tick.pagesThisTick, 0);
  assert.equal(tick.token, 'token-3');
  assert.ok(beginSyncRequest(tick));

  for (const [key, value] of [
    ['contactsHasMore', true], ['friendRequestsHasMore', true], ['blocksHasMore', true],
    ['stickerFavoritesHasMore', true],
  ]) {
    const partial = acceptSyncPage(tick, pageFlags({ token: 'token-4', [key]: value }));
    assert.equal(partial.roundComplete, false, `${key} keeps the round open`);
  }
  const complete = acceptSyncPage(tick, pageFlags({ token: 'token-4' }));
  assert.equal(complete.roundComplete, true);
  const reset = resetSyncProgress(complete);
  assert.equal(reset.token, null);
  assert.equal(reset.roundComplete, false);
  assert.equal(reset.pagesThisTick, 1);
});

test('collection segments are buffered per round and only published when has_more is false', () => {
  const page1 = accumulateCollectionPage(emptyCollectionRound(), [{ id: 'a' }], true);
  assert.equal(page1.completed, null);
  assert.equal(page1.state.done, false);
  assert.deepEqual(page1.state.items, [{ id: 'a' }]);
  const page2 = accumulateCollectionPage(page1.state, [{ id: 'b' }], false);
  assert.deepEqual(page2.completed, [{ id: 'a' }, { id: 'b' }]);
  assert.equal(page2.state.done, true);
  const afterDone = accumulateCollectionPage(page2.state, [{ id: 'c' }], false);
  assert.equal(afterDone.completed, null, 'a completed segment ignores stray later pages');
  assert.deepEqual(afterDone.state.items, [{ id: 'a' }, { id: 'b' }]);
  const empty = accumulateCollectionPage(emptyCollectionRound(), [], false);
  assert.deepEqual(empty.completed, [], 'a complete empty enumeration is a real empty collection');
});

test('write-triggered confirmation only resolves from a round that started after the write', () => {
  const done = roundDoneFromPage(pageFlags());
  assert.deepEqual(done, {
    control: true, rooms: true, contacts: true, friend_requests: true, blocks: true,
    sticker_favorites: true,
  });
  assert.equal(requirementSatisfied({ id: 1, notBeforeRound: 3, segments: ['contacts'] }, 2, done), false,
    'a completed earlier round cannot satisfy a later write');
  assert.equal(requirementSatisfied({ id: 1, notBeforeRound: 3, segments: ['contacts'] }, 3, done), true);
  const partial = emptyRoundDone();
  partial.contacts = true;
  partial.friend_requests = true;
  assert.equal(requirementSatisfied({ id: 1, notBeforeRound: 3, segments: ['contacts', 'blocks'] }, 3, partial), false);
  assert.equal(requirementSatisfied({ id: 1, notBeforeRound: 3, segments: ['contacts', 'friend_requests'] }, 3, partial), true);
  assert.equal(requirementSatisfied({ id: 1, notBeforeRound: 3, segments: ['rooms', 'control'] }, 3, partial), false);
});

test('sync_response_too_large falls back to a strictly smaller bounded limit and floors at 1', () => {
  assert.equal(nextSyncLimit(50), 25);
  assert.equal(nextSyncLimit(25), 12);
  assert.equal(nextSyncLimit(12), 6);
  assert.equal(nextSyncLimit(6), 3);
  assert.equal(nextSyncLimit(3), 1);
  assert.equal(nextSyncLimit(1), null, 'limit 1 failure is surfaced, never reduced to 0');
  assert.equal(nextSyncLimit(0), null);
  assert.equal(nextSyncLimit(-4), null);
  assert.equal(nextSyncLimit(1.5), null);
  assert.deepEqual(syncLimitFallbacks(50), [25, 12, 6, 3, 1]);
  assert.deepEqual(syncLimitFallbacks(1), []);
});

test('room recovery advances reconciliation only when the fixed round completes', () => {
  let room = observeRoomSummary(emptyRoomRecovery(), 10);
  assert.equal(canStartAfterChange(room), false);
  room = completeHistoryBaseline(room, 'baseline', 10);
  assert.equal(room.contentLoaded, true);
  assert.equal(room.reconciledChangeSeq, 10);
  assert.equal(canStartAfterChange(room), false);
  room = observeRoomSummary(room, 20);
  assert.equal(canStartAfterChange(room), true);
  room = beginAfterChangeRound(room);
  assert.equal(room.active, true);
  assert.equal(room.triggerSeq, 20);
  room = observeRoomSummary(room, 30);
  room = acceptAfterChangePage(room, true, 'part');
  assert.equal(room.reconciledChangeSeq, 10);
  assert.equal(room.active, true);
  assert.equal(room.contentToken, 'part');
  room = acceptAfterChangePage(room, false, 'done');
  assert.equal(room.reconciledChangeSeq, 20);
  assert.equal(room.active, false);
  assert.equal(canStartAfterChange(room), true);
  room = beginAfterChangeRound(room);
  assert.equal(room.triggerSeq, 30);
  assert.equal(room.contentToken, 'done');
});

test('room content reset is separate from sync reset and valid empty tokens do not get parsed', () => {
  let room = completeHistoryBaseline(observeRoomSummary(emptyRoomRecovery(), 5), '0-weird', 5);
  room = clearRoomContent(room);
  assert.equal(room.contentToken, null);
  assert.equal(room.contentLoaded, false);
  assert.equal(room.summaryChangeSeq, 5);
  assert.equal(canStartAfterChange(room), false);
  const reset = resetSyncProgress(emptySyncProgress());
  assert.equal(reset.token, null);
});
