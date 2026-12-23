import type { MessageView } from './messages.ts';
import type {
  MembershipView,
  RoomDetail,
  RoomMemberView,
  RoomPinView,
  RoomSummary,
} from '../../../shared/api/chat-types.ts';
import { compareSnowflakeIds } from '../../../shared/lib/snowflake-id.ts';

export type { MembershipView, RoomMemberView, RoomSummary };

export type GroupRole = 'owner' | 'admin' | 'member';

// Unknown roles must fail closed to the least privileged role on the client;
// the server remains the only authority for whether an operation is allowed.
export function normalizeRole(role: unknown): GroupRole {
  return role === 'owner' || role === 'admin' ? role : 'member';
}

export type ControlEvent = {
  control_seq: number;
  room_id: string;
  event_type: string;
  membership_epoch: number;
  acl_version: number;
  occurred_at: string;
};

export type MemberPage = {
  items: RoomMemberView[];
  has_more: boolean;
  next_cursor: string | null;
  acl_version: number;
};

export type MembersData = {
  items: RoomMemberView[];
  nextCursor: string | null;
  hasMore: boolean;
  initialized: boolean;
  aclVersion: number | null;
};

export type RoomInfoData = {
  roomId: string;
  announcement: string;
  memberCount: number;
  profileVersion: number;
};

function later(left: string, right: string) {
  return Date.parse(right) > Date.parse(left) ? right : left;
}

function newerMessage(left: MessageView | null, right: MessageView | null) {
  if (!left) return right;
  if (!right) return left;
  if (right.room_seq !== left.room_seq) return right.room_seq > left.room_seq ? right : left;
  return right.version > left.version ? right : left;
}

function normalizedMembership(membership: MembershipView): MembershipView {
  return { ...membership, role: normalizeRole(membership.role) };
}

function normalized(summary: RoomSummary): RoomSummary {
  return {
    ...summary,
    membership: normalizedMembership(summary.membership),
    has_unread: summary.last_seq > summary.membership.last_read_seq,
  };
}

export function mergeRoomSummary(
  existing: RoomSummary | undefined,
  incoming: RoomSummary,
): { summary: RoomSummary; accepted: boolean; epochChanged: boolean } {
  if (!existing) return { summary: normalized(incoming), accepted: true, epochChanged: false };
  const oldEpoch = existing.membership.membership_epoch;
  const newEpoch = incoming.membership.membership_epoch;
  if (newEpoch < oldEpoch) return { summary: existing, accepted: false, epochChanged: false };

  const incomingAcl = incoming.acl_version;
  const existingAcl = existing.acl_version;
  const incomingProfile = incoming.profile_version;
  const existingProfile = existing.profile_version;
  const aclWins = incomingAcl >= existingAcl;
  const profileWins = incomingProfile >= existingProfile;
  const preferencesWins = incoming.membership.preferences_version >= existing.membership.preferences_version;
  const epochChanged = newEpoch > oldEpoch;

  const membership: MembershipView = epochChanged
    ? normalizedMembership({
      ...incoming.membership,
      membership_epoch: newEpoch,
      role: normalizeRole(incoming.membership.role),
    })
    : normalizedMembership({
      membership_epoch: oldEpoch,
      // join_seq is immutable for one membership epoch.
      join_seq: existing.membership.join_seq,
      role: aclWins ? incoming.membership.role : existing.membership.role,
      muted_until: aclWins ? incoming.membership.muted_until : existing.membership.muted_until,
      pinned: preferencesWins ? incoming.membership.pinned : existing.membership.pinned,
      preferences_version: Math.max(
        existing.membership.preferences_version,
        incoming.membership.preferences_version,
      ),
      last_read_seq: Math.max(existing.membership.last_read_seq, incoming.membership.last_read_seq),
    });

  const lastSeq = Math.max(existing.last_seq, incoming.last_seq);
  const lastReadSeq = Math.max(existing.membership.last_read_seq, incoming.membership.last_read_seq);
  membership.last_read_seq = epochChanged ? incoming.membership.last_read_seq : lastReadSeq;
  const lastMessage = epochChanged
    ? incoming.last_message
    : incoming.last_message === null
      ? existing.last_message
      : newerMessage(existing.last_message, incoming.last_message);

  return {
    summary: normalized({
      ...existing,
      // Room identity fields never change.
      name: profileWins ? incoming.name : existing.name,
      created_by: existing.created_by,
      created_at: existing.created_at,
      membership,
      last_seq: lastSeq,
      last_change_seq: Math.max(existing.last_change_seq, incoming.last_change_seq),
      acl_version: Math.max(existingAcl, incomingAcl),
      status: aclWins ? incoming.status : existing.status,
      mute_all: aclWins ? incoming.mute_all : existing.mute_all,
      profile_version: Math.max(existingProfile, incomingProfile),
      avatar_file_id: profileWins ? incoming.avatar_file_id : existing.avatar_file_id,
      last_activity_at: later(existing.last_activity_at, incoming.last_activity_at),
      last_message: lastMessage,
      has_unread: lastSeq > membership.last_read_seq,
    }),
    accepted: true,
    epochChanged,
  };
}

export function applyPinToRoomSummary(
  summary: RoomSummary,
  pin: RoomPinView,
): { summary: RoomSummary; accepted: boolean } {
  if (summary.id !== pin.room_id) return { summary, accepted: false };
  const membership = summary.membership;
  // A pin response only carries membership_epoch/pinned/preferences_version.
  // A different epoch (or a stale version) cannot be merged into the current
  // membership fields; wait for a complete /sync round instead.
  if (pin.membership_epoch !== membership.membership_epoch) return { summary, accepted: false };
  if (pin.preferences_version < membership.preferences_version) {
    return { summary, accepted: false };
  }
  return {
    summary: normalized({
      ...summary,
      membership: {
        ...membership,
        pinned: pin.pinned,
        preferences_version: Math.max(membership.preferences_version, pin.preferences_version),
      },
    }),
    accepted: true,
  };
}

function compareRoomDirectory(
  left: RoomSummary,
  right: RoomSummary,
  pinnedFirst: boolean,
): number {
  if (pinnedFirst) {
    const pinned = Number(right.membership.pinned) - Number(left.membership.pinned);
    if (pinned !== 0) return pinned;
  }
  const leftTime = Date.parse(left.last_activity_at);
  const rightTime = Date.parse(right.last_activity_at);
  if (Number.isFinite(leftTime) && Number.isFinite(rightTime) && leftTime !== rightTime) {
    return rightTime - leftTime;
  }
  return compareSnowflakeIds(right.id, left.id);
}

// The pinned-first order is only rendered from a complete room directory.
// While the initial/full directory is not complete, keep the existing
// activity order and never claim a global pinned ordering.
export function sortRoomDirectory(rooms: RoomSummary[], complete: boolean): RoomSummary[] {
  return [...rooms].sort((left, right) => compareRoomDirectory(left, right, complete));
}

export function mergeRoomDirectory(
  existing: Record<string, RoomSummary>,
  incoming: RoomSummary[],
): { rooms: Record<string, RoomSummary>; epochChanged: string[]; acceptedIds: string[] } {
  const rooms = { ...existing };
  const epochChanged: string[] = [];
  const acceptedIds: string[] = [];
  for (const item of incoming) {
    const merged = mergeRoomSummary(rooms[item.id], item);
    if (!merged.accepted) continue;
    rooms[item.id] = merged.summary;
    acceptedIds.push(item.id);
    if (merged.epochChanged) epochChanged.push(item.id);
  }
  return { rooms, epochChanged, acceptedIds };
}

export function applyControlEvent(
  rooms: Record<string, RoomSummary>,
  event: ControlEvent,
): { rooms: Record<string, RoomSummary>; removedRoomId?: string; needsSummary: boolean } {
  const existing = rooms[event.room_id];
  if (event.event_type === 'room.removed') {
    if (!existing || event.membership_epoch < existing.membership.membership_epoch) {
      return { rooms, needsSummary: false };
    }
    const next = { ...rooms };
    delete next[event.room_id];
    return { rooms: next, removedRoomId: event.room_id, needsSummary: false };
  }
  if (event.event_type === 'room.added') {
    return {
      rooms,
      needsSummary: !existing || event.membership_epoch > existing.membership.membership_epoch,
    };
  }
  return { rooms, needsSummary: false };
}

export function replaceRoomDirectory(
  existing: Record<string, RoomSummary>,
  incoming: RoomSummary[],
): { rooms: Record<string, RoomSummary>; removedIds: string[]; epochChanged: string[]; acceptedIds: string[] } {
  const rooms: Record<string, RoomSummary> = {};
  const epochChanged: string[] = [];
  const acceptedIds: string[] = [];
  const present = new Set<string>();
  for (const item of incoming) {
    present.add(item.id);
    const merged = mergeRoomSummary(existing[item.id], item);
    rooms[item.id] = merged.summary;
    if (merged.accepted) acceptedIds.push(item.id);
    if (merged.epochChanged) epochChanged.push(item.id);
  }
  const removedIds = Object.keys(existing).filter(id => !present.has(id));
  return { rooms, removedIds, epochChanged, acceptedIds };
}

export function applyCreatedToRoomSummary(
  summary: RoomSummary,
  message: MessageView,
  viewerId: string | null = null,
): RoomSummary {
  const lastSeq = Math.max(summary.last_seq, message.room_seq);
  const membership = viewerId && message.sender_id === viewerId
    ? { ...summary.membership, last_read_seq: Math.max(summary.membership.last_read_seq, message.room_seq) }
    : summary.membership;
  const lastMessage = newerMessage(summary.last_message, message);
  return normalized({
    ...summary,
    membership,
    last_seq: lastSeq,
    last_activity_at: later(summary.last_activity_at, message.created_at),
    last_message: lastMessage,
  });
}

export function applyUpdatedToRoomSummary(summary: RoomSummary, message: MessageView): RoomSummary {
  if (!summary.last_message || summary.last_message.id !== message.id) return summary;
  if (message.version <= summary.last_message.version) return summary;
  return normalized({ ...summary, last_message: message });
}

export function applyReadToRoomSummary(summary: RoomSummary, lastReadSeq: number): RoomSummary {
  return normalized({
    ...summary,
    membership: {
      ...summary.membership,
      last_read_seq: Math.max(summary.membership.last_read_seq, lastReadSeq),
    },
  });
}

export function roomInfoFromDetail(detail: RoomDetail): RoomInfoData {
  return {
    roomId: detail.id,
    announcement: detail.announcement,
    memberCount: detail.member_count,
    profileVersion: detail.profile_version,
  };
}

export function mergeRoomInfo(existing: RoomInfoData | undefined, incoming: RoomInfoData): RoomInfoData {
  if (!existing) return incoming;
  if (incoming.profileVersion < existing.profileVersion) return existing;
  return incoming;
}

export function emptyMembers(): MembersData {
  return { items: [], nextCursor: null, hasMore: false, initialized: false, aclVersion: null };
}

export function membersPageConflicts(state: MembersData, page: MemberPage): boolean {
  return state.initialized && state.aclVersion !== null && state.aclVersion !== page.acl_version;
}

export function upsertMember(items: RoomMemberView[], incoming: RoomMemberView): RoomMemberView[] {
  const index = items.findIndex(item => item.user_id === incoming.user_id);
  if (index < 0) return [...items, incoming];
  const existing = items[index];
  if (incoming.membership_epoch < existing.membership_epoch) return items;
  const next = [...items];
  next[index] = incoming;
  return next;
}

export function mergeMembersPage(
  state: MembersData,
  page: MemberPage,
  mode: 'first' | 'next',
): MembersData {
  if (mode === 'next' && membersPageConflicts(state, page)) return state;
  let items = mode === 'first' ? [] : state.items;
  for (const member of page.items) items = upsertMember(items, member);
  return {
    items,
    hasMore: page.has_more,
    nextCursor: page.next_cursor,
    initialized: true,
    aclVersion: page.acl_version,
  };
}

export function removeMember(items: RoomMemberView[], userId: string): RoomMemberView[] {
  return items.filter(item => item.user_id !== userId);
}
