import type { MessageCreatedData, MessageUpdatedData } from '../../../shared/realtime/protocol.ts';
import type { MessagePage, MessageView } from '../../../shared/api/chat-types.ts';
import { compareSnowflakeIds } from '../../../shared/lib/snowflake-id.ts';

export type { MessageView };

export type RoomMessagesData = {
  byId: Record<string, MessageView>;
  orderedIds: string[];
  hasMoreOlder: boolean;
  nextBeforeSeq: number | null;
  initialized: boolean;
  // Lowest seq whose earlier history may still be unloaded (or is hidden by
  // join_seq). Seqs above floorSeq are expected to be contiguous.
  floorSeq: number;
  // Highest seq such that every seq in (floorSeq, contiguousSeq] is loaded.
  contiguousSeq: number;
  // Push order is not guaranteed: remember a recall that arrived before its
  // message so the tombstone applies once the create/history arrives.
  pendingUpdates: Record<string, MessageUpdatedData>;
};

export type HistoryPage = {
  items: MessageView[];
  has_more: boolean;
  next_before_seq: number | null;
};

export type AfterChangePage = {
  items: MessageView[];
  has_more: boolean;
  next: string;
};

export type MessageSequenceGap = {
  afterSeq: number;
  throughSeq: number;
};

export function emptyRoomMessages(): RoomMessagesData {
  return {
    byId: {},
    orderedIds: [],
    hasMoreOlder: false,
    nextBeforeSeq: null,
    initialized: false,
    floorSeq: 0,
    contiguousSeq: 0,
    pendingUpdates: {},
  };
}

function bySeq(a: MessageView, b: MessageView) {
  return a.room_seq - b.room_seq || compareSnowflakeIds(a.id, b.id);
}

export function mergeMessage(existing: MessageView | undefined, incoming: MessageView): MessageView {
  if (!existing) return incoming;
  if (existing.id !== incoming.id) throw new Error('Message id mismatch');
  return incoming.version > existing.version ? incoming : existing;
}

function mergeEntity(state: RoomMessagesData, message: MessageView): RoomMessagesData {
  const existing = state.byId[message.id];
  let merged = mergeMessage(existing, message);
  let pendingUpdates = state.pendingUpdates;
  const pending = pendingUpdates[message.id];
  if (pending) {
    if (pending.message_version > merged.version) merged = updatedMessage(merged, pending);
    pendingUpdates = { ...pendingUpdates };
    delete pendingUpdates[message.id];
  }
  if (existing === merged && pendingUpdates === state.pendingUpdates) return state;
  return { ...state, byId: { ...state.byId, [merged.id]: merged }, pendingUpdates };
}

function addToOrder(state: RoomMessagesData, message: MessageView): RoomMessagesData {
  if (state.orderedIds.includes(message.id)) return state;
  // Older-than-window history is merged by identity and shown when the older
  // page loads; it must not stretch the live window or fabricate a tail gap.
  if (message.room_seq <= state.floorSeq) return state;
  const orderedIds = [...state.orderedIds, message.id].sort((left, right) => {
    const leftMessage = state.byId[left];
    const rightMessage = state.byId[right];
    if (!leftMessage || !rightMessage) return 0;
    return bySeq(leftMessage, rightMessage);
  });
  return { ...state, orderedIds };
}

function computeContiguousSeq(state: RoomMessagesData): number {
  const present = new Set<number>();
  for (const id of state.orderedIds) {
    const message = state.byId[id];
    if (message) present.add(message.room_seq);
  }
  let seq = state.floorSeq;
  while (present.has(seq + 1)) seq += 1;
  return seq;
}

function withContiguousSeq(state: RoomMessagesData): RoomMessagesData {
  const contiguousSeq = computeContiguousSeq(state);
  return contiguousSeq === state.contiguousSeq ? state : { ...state, contiguousSeq };
}

export function messageFromCreated(data: MessageCreatedData): MessageView {
  return {
    id: data.message_id,
    room_id: data.room_id,
    room_seq: data.room_seq,
    sender_id: data.sender_id,
    client_msg_id: data.client_msg_id,
    content_type: data.content_type,
    content: data.content,
    version: data.message_version,
    recalled_at: null,
    recalled_by: null,
    created_at: data.created_at,
    updated_at: data.created_at,
  };
}

export function applyMessageCreated(state: RoomMessagesData, data: MessageCreatedData): RoomMessagesData {
  const message = messageFromCreated(data);
  let next = mergeEntity(state, message);
  if (next.initialized) {
    next = addToOrder(next, next.byId[message.id]);
    next = withContiguousSeq(next);
  }
  return next;
}

export function applyMessageEntity(state: RoomMessagesData, message: MessageView): RoomMessagesData {
  let next = mergeEntity(state, message);
  if (next.initialized) {
    next = addToOrder(next, next.byId[message.id]);
    next = withContiguousSeq(next);
  }
  return next;
}

export function applyMessageUpdated(state: RoomMessagesData, data: MessageUpdatedData): {
  data: RoomMessagesData;
  missing: boolean;
} {
  const existing = state.byId[data.message_id];
  if (!existing) {
    // Older-than-window recalls will be re-read from server state when the
    // older page loads; only hold updates for messages this window can show.
    if (data.room_seq <= state.floorSeq) return { data: state, missing: true };
    const previous = state.pendingUpdates[data.message_id];
    if (previous && previous.message_version >= data.message_version) {
      return { data: state, missing: true };
    }
    return {
      data: { ...state, pendingUpdates: { ...state.pendingUpdates, [data.message_id]: data } },
      missing: true,
    };
  }
  if (data.message_version <= existing.version) return { data: state, missing: false };
  return { data: mergeEntity(state, updatedMessage(existing, data)), missing: false };
}

export function updatedMessage(existing: MessageView, data: MessageUpdatedData): MessageView {
  return {
    ...existing,
    version: data.message_version,
    content: '',
    recalled_at: data.recalled_at,
    recalled_by: data.recalled_by,
    updated_at: data.recalled_at,
  };
}

export function applyHistoryPage(
  state: RoomMessagesData,
  page: HistoryPage,
  mode: 'replace' | 'older',
  options: { joinSeq?: number } = {},
): RoomMessagesData {
  const sorted = [...page.items].sort(bySeq);
  if (mode === 'replace') {
    const joinSeq = options.joinSeq ?? 0;
    const minSeq = sorted.length > 0 ? Math.min(...sorted.map(item => item.room_seq)) : null;
    const floorSeq = minSeq === null ? joinSeq : Math.max(joinSeq, minSeq - 1);
    let next: RoomMessagesData = {
      ...emptyRoomMessages(),
      floorSeq,
      contiguousSeq: floorSeq,
      pendingUpdates: state.pendingUpdates,
    };
    for (const item of sorted) next = mergeEntity(next, item);
    const orderedIds = Array.from(new Set(sorted.map(item => item.id)));
    next = {
      ...next,
      orderedIds,
      hasMoreOlder: page.has_more,
      nextBeforeSeq: page.next_before_seq,
      initialized: true,
    };
    return withContiguousSeq(next);
  }
  let next = state;
  for (const item of sorted) next = mergeEntity(next, item);
  const orderedIds = Array.from(new Set([...sorted.map(item => item.id), ...next.orderedIds]))
    .sort((left, right) => {
      const leftMessage = next.byId[left];
      const rightMessage = next.byId[right];
      if (!leftMessage || !rightMessage) return 0;
      return bySeq(leftMessage, rightMessage);
    });
  next = {
    ...next,
    orderedIds,
    hasMoreOlder: page.has_more,
    nextBeforeSeq: page.next_before_seq,
    initialized: true,
  };
  return withContiguousSeq(next);
}

export function applyAfterChangePage(state: RoomMessagesData, page: AfterChangePage): RoomMessagesData {
  let next = state;
  for (const item of [...page.items].sort(bySeq)) {
    next = mergeEntity(next, item);
    if (next.initialized) next = addToOrder(next, next.byId[item.id]);
  }
  return next.initialized ? withContiguousSeq(next) : next;
}

// Gap recovery: history after_seq can include accepted-but-not-yet-persisted
// rows. Merge them by identity/version and only then recompute the contiguous
// upper bound.
export function applyAfterSeqPage(state: RoomMessagesData, page: Pick<MessagePage, 'items'>): RoomMessagesData {
  if (!state.initialized) return state;
  let next = state;
  for (const item of [...page.items].sort(bySeq)) {
    next = mergeEntity(next, item);
    const merged = next.byId[item.id];
    if (merged) next = addToOrder(next, merged);
  }
  return withContiguousSeq(next);
}

// Returns the missing interval implied by the highest known seq. The caller
// must keep the gap pending until history fills it; a transient fetch failure
// never advances the contiguous bound.
export function sequenceGap(state: RoomMessagesData): MessageSequenceGap | null {
  if (!state.initialized) return null;
  let throughSeq: number | null = null;
  for (const id of state.orderedIds) {
    const message = state.byId[id];
    if (message && (throughSeq === null || message.room_seq > throughSeq)) throughSeq = message.room_seq;
  }
  if (throughSeq === null || throughSeq <= state.contiguousSeq) return null;
  return { afterSeq: state.contiguousSeq, throughSeq };
}
