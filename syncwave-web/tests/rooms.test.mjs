import test from 'node:test';
import assert from 'node:assert/strict';
import {
  applyControlEvent,
  applyCreatedToRoomSummary,
  applyPinToRoomSummary,
  applyReadToRoomSummary,
  applyUpdatedToRoomSummary,
  emptyMembers,
  membersPageConflicts,
  mergeMembersPage,
  mergeRoomDirectory,
  mergeRoomInfo,
  mergeRoomSummary,
  normalizeRole,
  removeMember,
  replaceRoomDirectory,
  roomInfoFromDetail,
  sortRoomDirectory,
  upsertMember,
} from '../src/features/chat/model/rooms.ts';

const room = '9007199254740993001';
const user = '9007199254740993002';
const member = '9007199254740993003';

function message(id, room_seq, version = 1, overrides = {}) {
  return {
    id, room_id: room, room_seq, sender_id: user, client_msg_id: `client-${id}`,
    content_type: 'text/plain', content: `content-${id}`, version,
    recalled_at: null, recalled_by: null, created_at: '2026-12-16T00:00:00Z',
    updated_at: '2026-12-16T00:00:00Z', ...overrides,
  };
}

function summary(epoch = 1, overrides = {}) {
  return {
    id: room, type: 'group', name: 'P1', created_by: user,
    last_seq: 1, last_change_seq: 1, acl_version: 1,
    status: 'active', mute_all: false, profile_version: 1, avatar_file_id: null,
    last_activity_at: '2026-12-16T00:00:00Z', created_at: '2026-12-16T00:00:00Z',
    membership: {
      membership_epoch: epoch, role: 'member', join_seq: 0, last_read_seq: 1, muted_until: null,
      pinned: false, preferences_version: 1,
    },
    has_unread: false, last_message: message('m1', 1), ...overrides,
  };
}

test('room summary rejects an old epoch and guards ACL fields independently of profile fields', () => {
  const current = summary(2, {
    last_seq: 5, acl_version: 4, profile_version: 3, name: 'Current',
    membership: {
      membership_epoch: 2, role: 'admin', join_seq: 5, last_read_seq: 5, muted_until: '2026-12-17T00:00:00Z',
      pinned: false, preferences_version: 1,
    },
  });
  assert.equal(mergeRoomSummary(current, summary(1, { acl_version: 99 })).accepted, false);

  const staleAcl = summary(2, {
    acl_version: 3, profile_version: 4, name: 'Renamed', status: 'disbanded', mute_all: true,
    last_seq: 4, last_message: message('m4', 4),
    membership: {
      membership_epoch: 2, role: 'member', join_seq: 9, last_read_seq: 4, muted_until: null,
      pinned: false, preferences_version: 1,
    },
  });
  const merged = mergeRoomSummary(current, staleAcl);
  assert.equal(merged.accepted, true);
  assert.equal(merged.epochChanged, false);
  assert.equal(merged.summary.acl_version, 4, 'ACL version never rolls back');
  assert.equal(merged.summary.membership.role, 'admin', 'lower ACL cannot demote the current role');
  assert.equal(merged.summary.membership.muted_until, '2026-12-17T00:00:00Z', 'lower ACL cannot clear mute');
  assert.equal(merged.summary.status, 'active');
  assert.equal(merged.summary.mute_all, false);
  assert.equal(merged.summary.profile_version, 4, 'profile version is independent of ACL');
  assert.equal(merged.summary.name, 'Renamed');
  assert.equal(merged.summary.membership.join_seq, 5, 'join_seq is immutable within an epoch');
  assert.equal(merged.summary.last_seq, 5);
  assert.equal(merged.summary.membership.last_read_seq, 5);
  assert.equal(merged.summary.has_unread, false);

  const staleProfile = summary(2, {
    acl_version: 5, profile_version: 2, name: 'Old Name', status: 'disbanded', mute_all: true,
    membership: {
      membership_epoch: 2, role: 'owner', join_seq: 5, last_read_seq: 5, muted_until: null,
      pinned: false, preferences_version: 1,
    },
  });
  const aclMerged = mergeRoomSummary(current, staleProfile);
  assert.equal(aclMerged.summary.acl_version, 5);
  assert.equal(aclMerged.summary.membership.role, 'owner');
  assert.equal(aclMerged.summary.status, 'disbanded');
  assert.equal(aclMerged.summary.mute_all, true);
  assert.equal(aclMerged.summary.name, 'Current', 'lower profile_version cannot overwrite the newer name');
  assert.equal(aclMerged.summary.profile_version, 3);

  const staleSeq = summary(2, {
    acl_version: 4, last_seq: 4, last_message: message('m4', 4),
    membership: {
      membership_epoch: 2, role: 'admin', join_seq: 5, last_read_seq: 4, muted_until: null,
      pinned: false, preferences_version: 1,
    },
  });
  const seqMerged = mergeRoomSummary(current, staleSeq);
  assert.equal(seqMerged.summary.last_seq, 5);
  assert.equal(seqMerged.summary.membership.last_read_seq, 5);
  assert.equal(seqMerged.summary.has_unread, false);
});

test('new membership epoch accepts new membership identity while room-level versions stay guarded', () => {
  const current = summary(2, {
    acl_version: 4, profile_version: 3, name: 'Current', status: 'disbanded', mute_all: true,
    membership: {
      membership_epoch: 2, role: 'admin', join_seq: 5, last_read_seq: 5, muted_until: '2026-12-17T00:00:00Z',
      pinned: false, preferences_version: 1,
    },
  });
  const rejoined = summary(3, {
    last_seq: 20, acl_version: 4, profile_version: 3, name: 'Current', status: 'active', mute_all: true,
    last_message: null,
    membership: {
      membership_epoch: 3, role: 'member', join_seq: 20, last_read_seq: 20, muted_until: null,
      pinned: false, preferences_version: 1,
    },
  });
  const merged = mergeRoomSummary(current, rejoined);
  assert.equal(merged.accepted, true);
  assert.equal(merged.epochChanged, true);
  assert.equal(merged.summary.membership.membership_epoch, 3);
  assert.equal(merged.summary.membership.role, 'member');
  assert.equal(merged.summary.membership.join_seq, 20);
  assert.equal(merged.summary.membership.last_read_seq, 20);
  assert.equal(merged.summary.membership.muted_until, null);
  assert.equal(merged.summary.last_message, null, 'new epoch replaces the member-visible last message');

  const olderProfileRejoin = summary(4, {
    acl_version: 2, profile_version: 1, name: 'Old', status: 'active', mute_all: false,
    membership: {
      membership_epoch: 4, role: 'owner', join_seq: 30, last_read_seq: 30, muted_until: null,
      pinned: false, preferences_version: 1,
    },
  });
  const guarded = mergeRoomSummary(current, olderProfileRejoin);
  assert.equal(guarded.epochChanged, true);
  assert.equal(guarded.summary.membership.role, 'owner', 'new epoch role is accepted');
  assert.equal(guarded.summary.status, 'disbanded', 'lower ACL status cannot resurrect a disbanded room');
  assert.equal(guarded.summary.mute_all, true);
  assert.equal(guarded.summary.name, 'Current', 'lower profile version cannot overwrite newer name');
  assert.equal(guarded.summary.acl_version, 4);
  assert.equal(guarded.summary.profile_version, 3);
});

test('unknown roles fail closed and room info is guarded by profile_version', () => {
  assert.equal(normalizeRole('owner'), 'owner');
  assert.equal(normalizeRole('admin'), 'admin');
  assert.equal(normalizeRole('member'), 'member');
  assert.equal(normalizeRole('super_admin'), 'member');
  assert.equal(normalizeRole(undefined), 'member');
  const merged = mergeRoomSummary(undefined, summary(1, {
    membership: {
      membership_epoch: 1, role: 'super_admin', join_seq: 0, last_read_seq: 0, muted_until: null,
      pinned: false, preferences_version: 1,
    },
  }));
  assert.equal(merged.summary.membership.role, 'member');

  const first = roomInfoFromDetail({
    ...summary(1, { profile_version: 2 }), announcement: 'a1', member_count: 2,
  });
  assert.deepEqual(first, { roomId: room, announcement: 'a1', memberCount: 2, profileVersion: 2 });
  const newer = { ...first, announcement: 'a2', profileVersion: 3 };
  assert.equal(mergeRoomInfo(first, { ...first, announcement: 'stale', profileVersion: 1 }).announcement, 'a1');
  assert.equal(mergeRoomInfo(first, { ...first, announcement: 'same', profileVersion: 2 }).announcement, 'same');
  assert.equal(mergeRoomInfo(first, newer).announcement, 'a2');
  assert.equal(mergeRoomInfo(newer, { ...first, announcement: 'old', profileVersion: 1 }).announcement, 'a2');
});

test('control removal is guarded by epoch and directory pages never delete absent rooms', () => {
  const current = summary(3);
  const oldRemove = { control_seq: 1, room_id: room, event_type: 'room.removed', membership_epoch: 2, acl_version: 2, occurred_at: 'x' };
  assert.equal(applyControlEvent({ [room]: current }, oldRemove).removedRoomId, undefined);
  const remove = { ...oldRemove, membership_epoch: 3 };
  assert.equal(applyControlEvent({ [room]: current }, remove).removedRoomId, room);
  assert.equal(applyControlEvent({ [room]: current }, { ...oldRemove, event_type: 'room.added', membership_epoch: 4 }).needsSummary, true);

  const other = summary(1, { id: '9007199254740993009' });
  const directory = mergeRoomDirectory({ [room]: current }, [summary(3)]);
  assert.equal(Object.keys(directory.rooms).length, 1);
  assert.ok(directory.rooms[room]);
  const replaced = replaceRoomDirectory({ [room]: current, [other.id]: other }, [summary(3)]);
  assert.deepEqual(replaced.removedIds, [other.id]);
  assert.equal(replaced.rooms[room].id, room);
});

test('display summaries mirror real message/read events without changing membership epoch', () => {
  const base = summary(1, { last_read_seq: 1, last_seq: 1, last_message: message('m1', 1), membership: {
    membership_epoch: 1, role: 'member', join_seq: 0, last_read_seq: 1, muted_until: null,
    pinned: false, preferences_version: 1,
  } });
  const own = applyCreatedToRoomSummary(base, message('m2', 2, 1, { sender_id: user }), user);
  assert.equal(own.last_seq, 2);
  assert.equal(own.membership.last_read_seq, 2);
  assert.equal(own.has_unread, false);
  assert.equal(own.last_message.id, 'm2');
  const other = applyCreatedToRoomSummary(base, message('m2', 2, 1, { sender_id: member }), user);
  assert.equal(other.has_unread, true);
  assert.equal(other.membership.last_read_seq, 1);
  const recalled = applyUpdatedToRoomSummary(other, message('m2', 2, 2, { content: '', recalled_at: '2026-12-16T00:00:03Z', recalled_by: member }));
  assert.equal(recalled.last_message.version, 2);
  assert.equal(recalled.last_message.content, '');
  const read = applyReadToRoomSummary(other, 2);
  assert.equal(read.has_unread, false);
  assert.equal(read.membership.last_read_seq, 2);
  assert.equal(other.membership.membership_epoch, base.membership.membership_epoch);
});

test('member pages are acl_version consistent and stale epoch cannot overwrite a rejoin', () => {
  const one = { user_id: member, role: 'member', membership_epoch: 2, join_seq: 1, muted_until: null, joined_at: 'x' };
  let data = mergeMembersPage(emptyMembers(), { items: [one], has_more: true, next_cursor: 'c', acl_version: 4 }, 'first');
  assert.equal(data.items.length, 1);
  assert.equal(data.hasMore, true);
  assert.equal(data.aclVersion, 4);
  assert.equal(membersPageConflicts(data, { items: [], has_more: false, next_cursor: null, acl_version: 5 }), true);
  assert.equal(membersPageConflicts(data, { items: [], has_more: false, next_cursor: null, acl_version: 4 }), false);
  const conflicting = mergeMembersPage(
    data,
    { items: [{ ...one, role: 'owner' }], has_more: true, next_cursor: 'd', acl_version: 5 },
    'next',
  );
  assert.equal(conflicting, data, 'pages from a different acl_version are never mixed');
  data = mergeMembersPage(data, { items: [{ ...one, role: 'admin' }], has_more: false, next_cursor: null, acl_version: 4 }, 'next');
  assert.equal(data.items[0].role, 'admin');
  assert.equal(data.hasMore, false);
  data = mergeMembersPage(data, { items: [{ ...one, membership_epoch: 3, role: 'owner' }], has_more: false, next_cursor: null, acl_version: 5 }, 'first');
  assert.equal(data.items[0].membership_epoch, 3);
  assert.equal(data.aclVersion, 5);
  assert.equal(upsertMember(data.items, { ...one, membership_epoch: 2 }).length, 1);
  assert.equal(upsertMember(data.items, { ...one, membership_epoch: 2 })[0].membership_epoch, 3);
  assert.equal(removeMember(data.items, member).length, 0);
});

test('pin fields are guarded independently by preferences_version and epoch', () => {
  const current = summary(2, {
    acl_version: 4, profile_version: 3, name: 'Current',
    membership: {
      membership_epoch: 2, role: 'admin', join_seq: 5, last_read_seq: 5, muted_until: null,
      pinned: true, preferences_version: 3,
    },
  });
  const stalePreferences = summary(2, {
    acl_version: 3, name: 'Old', status: 'disbanded',
    membership: {
      membership_epoch: 2, role: 'member', join_seq: 9, last_read_seq: 4, muted_until: null,
      pinned: false, preferences_version: 2,
    },
  });
  const kept = mergeRoomSummary(current, stalePreferences);
  assert.equal(kept.accepted, true);
  assert.equal(kept.summary.membership.pinned, true, 'older preferences_version cannot overwrite a new pin');
  assert.equal(kept.summary.membership.preferences_version, 3);
  assert.equal(kept.summary.membership.role, 'admin', 'stale ACL cannot demote role');
  assert.equal(kept.summary.status, 'active', 'stale ACL cannot overwrite status');
  assert.equal(kept.summary.name, 'Current');

  const newerPin = summary(2, {
    acl_version: 3, profile_version: 3, name: 'Current',
    membership: {
      membership_epoch: 2, role: 'admin', join_seq: 5, last_read_seq: 5, muted_until: null,
      pinned: false, preferences_version: 4,
    },
  });
  const unpinned = mergeRoomSummary(current, newerPin);
  assert.equal(unpinned.summary.membership.pinned, false);
  assert.equal(unpinned.summary.membership.preferences_version, 4);
  assert.equal(unpinned.summary.acl_version, 4);
  assert.equal(unpinned.summary.membership.role, 'admin', 'preferences update does not touch ACL fields');

  const sameVersion = mergeRoomSummary(current, summary(2, {
    membership: {
      membership_epoch: 2, role: 'admin', join_seq: 5, last_read_seq: 5, muted_until: null,
      pinned: false, preferences_version: 3,
    },
  }));
  assert.equal(sameVersion.summary.membership.pinned, false,
    'same-version authoritative value is accepted instead of ignored');

  const rejoin = summary(3, {
    membership: {
      membership_epoch: 3, role: 'member', join_seq: 20, last_read_seq: 20, muted_until: null,
      pinned: false, preferences_version: 1,
    },
  });
  const reset = mergeRoomSummary(current, rejoin);
  assert.equal(reset.epochChanged, true);
  assert.equal(reset.summary.membership.pinned, false, 'new epoch resets preference');
  assert.equal(reset.summary.membership.preferences_version, 1);
  assert.equal(mergeRoomSummary(current, summary(1, {
    membership: {
      membership_epoch: 1, role: 'member', join_seq: 0, last_read_seq: 0, muted_until: null,
      pinned: true, preferences_version: 99,
    },
  })).accepted, false, 'old epoch pin never resurrects');
});

test('pin responses merge only with the current epoch and a non-older preferences_version', () => {
  const current = summary(2, {
    membership: {
      membership_epoch: 2, role: 'member', join_seq: 1, last_read_seq: 1, muted_until: null,
      pinned: false, preferences_version: 1,
    },
  });
  const newer = applyPinToRoomSummary(current, {
    room_id: room, membership_epoch: 2, pinned: true, preferences_version: 2,
  });
  assert.equal(newer.accepted, true);
  assert.equal(newer.summary.membership.pinned, true);
  assert.equal(newer.summary.membership.preferences_version, 2);
  assert.equal(newer.summary.acl_version, current.acl_version);
  assert.equal(newer.summary.last_activity_at, current.last_activity_at);

  const stale = applyPinToRoomSummary(newer.summary, {
    room_id: room, membership_epoch: 2, pinned: false, preferences_version: 1,
  });
  assert.equal(stale.accepted, false);
  assert.equal(stale.summary, newer.summary);
  assert.equal(stale.summary.membership.pinned, true);

  const oldEpoch = applyPinToRoomSummary(newer.summary, {
    room_id: room, membership_epoch: 1, pinned: false, preferences_version: 99,
  });
  assert.equal(oldEpoch.accepted, false);
  assert.equal(oldEpoch.summary, newer.summary);

  const newEpoch = applyPinToRoomSummary(newer.summary, {
    room_id: room, membership_epoch: 3, pinned: false, preferences_version: 1,
  });
  assert.equal(newEpoch.accepted, false, 'new epoch needs a complete sync to merge membership fields');
  assert.equal(applyPinToRoomSummary(newer.summary, {
    room_id: '9007199254740993009', membership_epoch: 2, pinned: false, preferences_version: 3,
  }).accepted, false);

  const sameVersion = applyPinToRoomSummary(newer.summary, {
    room_id: room, membership_epoch: 2, pinned: false, preferences_version: 2,
  });
  assert.equal(sameVersion.accepted, true);
  assert.equal(sameVersion.summary.membership.pinned, false);
});

test('complete directory sorts pinned first, then activity, then ID descending', () => {
  const mk = (id, activity, pinned, preferencesVersion = 1) => summary(1, {
    id,
    last_activity_at: activity,
    membership: {
      membership_epoch: 1, role: 'member', join_seq: 0, last_read_seq: 0, muted_until: null,
      pinned, preferences_version: preferencesVersion,
    },
  });
  const pinnedOld = mk('9007199254740993004', '2026-12-16T00:00:01Z', true);
  const pinnedNew = mk('9007199254740993003', '2026-12-16T00:00:09Z', true);
  const pinnedTieHigh = mk('9007199254740993008', '2026-12-16T00:00:09Z', true);
  const unpinnedNew = mk('9007199254740993005', '2026-12-16T00:00:08Z', false);
  const unpinnedOld = mk('9007199254740993006', '2026-12-16T00:00:02Z', false);
  const unpinnedTieHigh = mk('9007199254740993007', '2026-12-16T00:00:02Z', false);
  const input = [unpinnedOld, pinnedOld, unpinnedNew, pinnedTieHigh, pinnedNew, unpinnedTieHigh];
  const ordered = sortRoomDirectory(input, true);
  assert.deepEqual(ordered.map(item => item.id), [
    pinnedTieHigh.id, pinnedNew.id, pinnedOld.id,
    unpinnedNew.id, unpinnedTieHigh.id, unpinnedOld.id,
  ]);
  assert.deepEqual(input.map(item => item.id), [
    unpinnedOld.id, pinnedOld.id, unpinnedNew.id, pinnedTieHigh.id, pinnedNew.id, unpinnedTieHigh.id,
  ], 'sorting does not mutate the authoritative collection');
  const incomplete = sortRoomDirectory(input, false);
  assert.deepEqual(incomplete.map(item => item.id), [
    pinnedTieHigh.id, pinnedNew.id, unpinnedNew.id, unpinnedTieHigh.id, unpinnedOld.id, pinnedOld.id,
  ], 'incomplete directory keeps activity order and does not claim pinned-first');
});

test('avatar_file_id is guarded by profile_version with room name', () => {
  const current = summary(1, {
    profile_version: 3, name: 'Current', avatar_file_id: '9007199254740993010',
  });
  const stale = summary(1, {
    profile_version: 2, name: 'Old', avatar_file_id: '9007199254740993011',
  });
  const kept = mergeRoomSummary(current, stale);
  assert.equal(kept.summary.avatar_file_id, '9007199254740993010');
  assert.equal(kept.summary.name, 'Current');
  assert.equal(kept.summary.profile_version, 3);
  const newer = mergeRoomSummary(current, summary(1, {
    profile_version: 4, name: 'Current', avatar_file_id: null,
  }));
  assert.equal(newer.summary.avatar_file_id, null);
  assert.equal(newer.summary.profile_version, 4);
});
