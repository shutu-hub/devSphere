import type { Conversation, HistoryPageState, RoomId } from './types'

export type SyncCompleteness = 'complete' | 'partial' | 'failed' | 'idle'

export interface SyncState {
  status: SyncCompleteness
  lastSyncedAt: number | null
  errorMessage: string | null
  /** Active room may load history; inactive rooms only refresh list snapshot. */
  activeRoomId: RoomId | null
}

export function createInitialSyncState(): SyncState {
  return {
    status: 'idle',
    lastSyncedAt: null,
    errorMessage: null,
    activeRoomId: null
  }
}

export function createHistoryPageState(): HistoryPageState {
  return {
    cursor: null,
    hasMore: true,
    loading: false,
    error: null,
    requestToken: 0
  }
}

/**
 * Merge conversation list snapshot without inventing unread from history walks.
 * History APIs have read side-effects on the backend — never background-walk all rooms.
 */
export function mergeConversationSnapshot(
  current: Conversation[],
  incoming: Conversation[]
): Conversation[] {
  const map = new Map(current.map((c) => [c.id, c]))
  for (const item of incoming) {
    const prev = map.get(item.id)
    if (!prev) {
      map.set(item.id, item)
      continue
    }
    map.set(item.id, {
      ...prev,
      ...item,
      draft: prev.draft,
      pinned: prev.pinned ?? item.pinned,
      muted: prev.muted ?? item.muted,
      // Prefer server unread on snapshot refresh
      unreadNum: item.unreadNum
    })
  }
  return [...map.values()].sort((a, b) => {
    const pin = Number(Boolean(b.pinned)) - Number(Boolean(a.pinned))
    if (pin !== 0) return pin
    return b.activeTime - a.activeTime
  })
}

export function beginHistoryRequest(
  page: HistoryPageState,
  cursor: string | null | undefined
): HistoryPageState | null {
  if (page.loading) return null
  if (cursor != null && page.cursor != null && cursor !== page.cursor && cursor !== undefined) {
    // Allow explicit cursor; same cursor concurrent blocked by loading flag.
  }
  return {
    ...page,
    loading: true,
    error: null,
    requestToken: page.requestToken + 1
  }
}

export function failHistoryRequest(
  page: HistoryPageState,
  token: number,
  error: HistoryPageState['error']
): HistoryPageState {
  if (token !== page.requestToken) return page
  return {
    ...page,
    loading: false,
    error,
    // Failure must NOT force hasMore=false
    hasMore: page.hasMore
  }
}

export function completeHistoryRequest(
  page: HistoryPageState,
  token: number,
  nextCursor: string | null,
  hasMore: boolean
): HistoryPageState {
  if (token !== page.requestToken) return page
  return {
    ...page,
    loading: false,
    error: null,
    cursor: nextCursor,
    hasMore
  }
}

export function markSyncPartial(state: SyncState, message: string): SyncState {
  return {
    ...state,
    status: 'partial',
    errorMessage: message,
    lastSyncedAt: Date.now()
  }
}

export function markSyncComplete(state: SyncState): SyncState {
  return {
    ...state,
    status: 'complete',
    errorMessage: null,
    lastSyncedAt: Date.now()
  }
}

export function markSyncFailed(state: SyncState, message: string): SyncState {
  return {
    ...state,
    status: 'failed',
    errorMessage: message,
    lastSyncedAt: Date.now()
  }
}
