import type { CallView } from '../../shared/realtime/protocol.ts';

const RETAINED_INACTIVE = 256;
const FRESH_INVITE_MS = 12_000;

type CallEntry = { version: number; changed: number; verifiedAt: number; view: CallView | null };
export type CallState = { revision: number; entries: Record<string, CallEntry> };

export function emptyCalls(): CallState {
  return { revision: 0, entries: {} };
}

function activeView(view: CallView): CallView | null {
  return view.state !== 'ended' && view.my_seat.media_state !== 'disconnected' &&
    ['invited', 'joining', 'joined'].includes(view.my_seat.state) ? view : null;
}

function retainRecentInactive(state: CallState): CallState {
  const inactive = Object.entries(state.entries).filter(([, entry]) => !entry.view);
  if (inactive.length <= RETAINED_INACTIVE) return state;
  inactive.sort(([, left], [, right]) => right.changed - left.changed);
  for (const [id] of inactive.slice(RETAINED_INACTIVE)) delete state.entries[id];
  return state;
}

export function applyCallEvent(state: CallState, view: CallView, now: number): CallState {
  if ((state.entries[view.call_id]?.version ?? 0) >= view.version) return state;
  const revision = state.revision + 1;
  return retainRecentInactive({ revision, entries: { ...state.entries,
    [view.call_id]: { version: view.version, changed: revision, verifiedAt: now, view: activeView(view) },
  } });
}

export function applyCallSnapshot(
  state: CallState, startedAtRevision: number, views: readonly CallView[], complete: boolean, now: number,
): CallState {
  const revision = state.revision + 1;
  const entries = { ...state.entries };
  const present = new Set<string>();
  for (const view of views) {
    present.add(view.call_id);
    const before = entries[view.call_id];
    if (before && (before.version > view.version ||
      (before.version === view.version && before.changed > startedAtRevision))) continue;
    entries[view.call_id] = { version: view.version, changed: revision, verifiedAt: now, view: activeView(view) };
  }
  if (complete) {
    for (const [id, entry] of Object.entries(entries)) {
      if (entry.view && !present.has(id) && entry.changed <= startedAtRevision) {
        entries[id] = { ...entry, changed: revision, view: null };
      }
    }
  }
  return retainRecentInactive({ revision, entries });
}

export function confirmCallDeclined(state: CallState, id: string, version: number, now: number): CallState {
  if ((state.entries[id]?.version ?? 0) > version) return state;
  const revision = state.revision + 1;
  return retainRecentInactive({ revision, entries: { ...state.entries,
    [id]: { version, changed: revision, verifiedAt: now, view: null },
  } });
}

export function incomingCalls(state: CallState, userId: string, now: number): Array<{ view: CallView; expiresAt: number }> {
  const result = [];
  for (const { view, verifiedAt } of Object.values(state.entries)) {
    if (!view || view.my_seat.state !== 'invited' || view.initiator_user_id === userId) continue;
    const deadline = view.ring_deadline === null ? Infinity : Date.parse(view.ring_deadline);
    const expiresAt = Math.min(deadline, verifiedAt + FRESH_INVITE_MS);
    if (expiresAt > now) result.push({ view, expiresAt });
  }
  return result.sort((left, right) => Date.parse(right.view.created_at) - Date.parse(left.view.created_at) ||
    right.view.call_id.length - left.view.call_id.length || right.view.call_id.localeCompare(left.view.call_id));
}
