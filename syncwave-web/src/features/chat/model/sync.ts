export const SYNC_COLLECTION_SEGMENTS = ['contacts', 'friend_requests', 'blocks', 'sticker_favorites'] as const;
export type SyncCollectionSegment = (typeof SYNC_COLLECTION_SEGMENTS)[number];
export const AUTHORITATIVE_SEGMENTS = ['control', 'rooms', 'contacts', 'friend_requests', 'blocks', 'sticker_favorites'] as const;
export type AuthoritativeSegment = (typeof AUTHORITATIVE_SEGMENTS)[number];

export type SyncPageResult = {
  token: string;
  controlHasMore: boolean;
  roomsHasMore: boolean;
  contactsHasMore: boolean;
  friendRequestsHasMore: boolean;
  blocksHasMore: boolean;
  stickerFavoritesHasMore: boolean;
};

export type SyncProgress = {
  token: string | null;
  inFlight: boolean;
  pagesThisTick: number;
  roundComplete: boolean;
};

export const SYNC_PAGES_PER_TICK = 4;
export const DEFAULT_SYNC_LIMIT = 50;
export const MIN_SYNC_LIMIT = 1;
const MAX_SYNC_LIMIT_FALLBACKS = 8;

// BFF returns 502 sync_response_too_large without a token or pages when a real
// page exceeds the 2 MiB cap. The same cursor may be retried with a strictly
// smaller, bounded page limit; never go below 1 and never advance the cursor.
export function nextSyncLimit(limit: number): number | null {
  if (!Number.isSafeInteger(limit) || limit <= MIN_SYNC_LIMIT) return null;
  return Math.max(MIN_SYNC_LIMIT, Math.floor(limit / 2));
}

export function syncLimitFallbacks(limit: number): number[] {
  const sequence: number[] = [];
  let current = limit;
  for (let step = 0; step < MAX_SYNC_LIMIT_FALLBACKS; step += 1) {
    const next = nextSyncLimit(current);
    if (next === null) break;
    sequence.push(next);
    current = next;
  }
  return sequence;
}

export function emptySyncProgress(): SyncProgress {
  return { token: null, inFlight: false, pagesThisTick: 0, roundComplete: false };
}

export function beginSyncRequest(progress: SyncProgress): SyncProgress | null {
  if (progress.inFlight || progress.pagesThisTick >= SYNC_PAGES_PER_TICK) return null;
  return { ...progress, inFlight: true };
}

export function acceptSyncPage(progress: SyncProgress, page: SyncPageResult): SyncProgress {
  return {
    token: page.token,
    inFlight: false,
    pagesThisTick: progress.pagesThisTick + 1,
    roundComplete: !page.controlHasMore && !page.roomsHasMore && !page.contactsHasMore &&
      !page.friendRequestsHasMore && !page.blocksHasMore && !page.stickerFavoritesHasMore,
  };
}

export function failSyncRequest(progress: SyncProgress): SyncProgress {
  return {
    ...progress,
    inFlight: false,
    pagesThisTick: progress.pagesThisTick + 1,
  };
}

export function nextSyncTick(progress: SyncProgress): SyncProgress {
  if (progress.inFlight) return progress;
  return { ...progress, pagesThisTick: 0 };
}

export function resetSyncProgress(progress: SyncProgress): SyncProgress {
  return { ...emptySyncProgress(), pagesThisTick: progress.pagesThisTick };
}

// A collection segment is published to the authoritative Query cache only after
// the server marks the full enumeration for the current round as complete.
export type CollectionRound<T> = { items: T[]; done: boolean };

export function emptyCollectionRound<T>(): CollectionRound<T> {
  return { items: [], done: false };
}

export function accumulateCollectionPage<T>(
  state: CollectionRound<T>,
  items: T[],
  hasMore: boolean,
): { state: CollectionRound<T>; completed: T[] | null } {
  if (state.done) return { state, completed: null };
  const nextItems = [...state.items, ...items];
  if (hasMore) return { state: { items: nextItems, done: false }, completed: null };
  return { state: { items: nextItems, done: true }, completed: nextItems };
}

export function emptyRoundDone(): Record<AuthoritativeSegment, boolean> {
  return {
    control: false, rooms: false, contacts: false, friend_requests: false, blocks: false,
    sticker_favorites: false,
  };
}

export function roundDoneFromPage(page: SyncPageResult): Record<AuthoritativeSegment, boolean> {
  return {
    control: !page.controlHasMore,
    rooms: !page.roomsHasMore,
    contacts: !page.contactsHasMore,
    friend_requests: !page.friendRequestsHasMore,
    blocks: !page.blocksHasMore,
    sticker_favorites: !page.stickerFavoritesHasMore,
  };
}

export type PendingRequirement = {
  id: number;
  notBeforeRound: number;
  segments: AuthoritativeSegment[];
};

// A write-triggered confirmation only resolves from a round whose first request
// started after the write committed. Segments from an earlier round never count,
// even if the same segment completed there.
export function requirementSatisfied(
  requirement: PendingRequirement,
  roundId: number,
  done: Record<AuthoritativeSegment, boolean>,
): boolean {
  return roundId >= requirement.notBeforeRound &&
    requirement.segments.every(segment => done[segment]);
}

export type RoomRecovery = {
  summaryChangeSeq: number;
  reconciledChangeSeq: number;
  contentToken: string | null;
  contentLoaded: boolean;
  active: boolean;
  triggerSeq: number | null;
  hasMore: boolean;
};

export function emptyRoomRecovery(): RoomRecovery {
  return {
    summaryChangeSeq: 0,
    reconciledChangeSeq: 0,
    contentToken: null,
    contentLoaded: false,
    active: false,
    triggerSeq: null,
    hasMore: false,
  };
}

export function observeRoomSummary(progress: RoomRecovery, lastChangeSeq: number): RoomRecovery {
  if (!Number.isSafeInteger(lastChangeSeq) || lastChangeSeq < 0) return progress;
  return { ...progress, summaryChangeSeq: Math.max(progress.summaryChangeSeq, lastChangeSeq) };
}

export function completeHistoryBaseline(
  progress: RoomRecovery,
  changeToken: string,
  triggerSeq: number,
): RoomRecovery {
  return {
    ...progress,
    contentToken: changeToken,
    contentLoaded: true,
    reconciledChangeSeq: triggerSeq,
    active: false,
    triggerSeq: null,
    hasMore: false,
  };
}

export function canStartAfterChange(progress: RoomRecovery): boolean {
  return progress.contentLoaded && !progress.active && progress.summaryChangeSeq > progress.reconciledChangeSeq;
}

export function beginAfterChangeRound(progress: RoomRecovery): RoomRecovery | null {
  if (!canStartAfterChange(progress)) return null;
  return {
    ...progress,
    active: true,
    triggerSeq: progress.summaryChangeSeq,
    hasMore: true,
  };
}

export function acceptAfterChangePage(
  progress: RoomRecovery,
  hasMore: boolean,
  token: string,
): RoomRecovery {
  if (!progress.active) return progress;
  if (hasMore) {
    return { ...progress, contentToken: token, hasMore: true };
  }
  return {
    ...progress,
    contentToken: token,
    active: false,
    hasMore: false,
    reconciledChangeSeq: progress.triggerSeq ?? progress.reconciledChangeSeq,
    triggerSeq: null,
  };
}

export function failAfterChangePage(progress: RoomRecovery): RoomRecovery {
  return { ...progress, hasMore: progress.active };
}

export function clearRoomContent(progress: RoomRecovery): RoomRecovery {
  return {
    ...progress,
    contentToken: null,
    contentLoaded: false,
    active: false,
    triggerSeq: null,
    hasMore: false,
  };
}

export function resetRoomRecovery(): RoomRecovery {
  return emptyRoomRecovery();
}
