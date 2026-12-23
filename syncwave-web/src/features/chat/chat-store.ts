import { create } from 'zustand';
import { initialConnection, type ConnectionState } from './model/connection.ts';
import { createPendingSession, type PendingState } from './model/pending.ts';
import type { AuthoritativeSegment } from './model/sync.ts';

export type Workspace = 'messages' | 'contacts' | 'moments' | 'agent';

export type RelationGuard = {
  key: string;
  targetId: string | null;
  state: 'pending' | 'failed';
  segments: AuthoritativeSegment[];
  blocksSending: boolean;
  message?: string;
};

export type PinUiState =
  | { state: 'pending'; desiredPinned: boolean }
  | { state: 'failed'; desiredPinned: boolean; message: string; canRetry: boolean };

type ChatDraft = { text: string };

export type ChatUiState = {
  ready: boolean;
  accountId: string | null;
  workspace: Workspace;
  selectedRoomId: string | null;
  jumpToMessage: { roomId: string; messageId: string } | null;
  drafts: Record<string, ChatDraft>;
  pending: PendingState;
  connection: ConnectionState;
  storageError: string | null;
  stale: boolean;
  syncRebuilding: boolean;
  directoryComplete: boolean;
  guards: Record<string, RelationGuard>;
  pinStates: Record<string, PinUiState>;
  startSession(accountId: string, generation: number): void;
  markReady(): void;
  stopSession(): void;
  setWorkspace(workspace: Workspace): void;
  setSelectedRoom(roomId: string | null): void;
  setJumpToMessage(target: { roomId: string; messageId: string } | null): void;
  setDraft(roomId: string, value: string): void;
  clearDraft(roomId: string, expected: ChatDraft): void;
  setPending(pending: PendingState): void;
  setConnection(connection: ConnectionState): void;
  setStorageError(error: string | null): void;
  setStale(stale: boolean): void;
  setSyncRebuilding(rebuilding: boolean): void;
  setDirectoryComplete(complete: boolean): void;
  setGuard(guard: RelationGuard): void;
  failGuard(key: string, message: string): void;
  clearGuard(key: string): void;
  setPinPending(roomId: string, desiredPinned: boolean): void;
  setPinFailed(roomId: string, desiredPinned: boolean, message: string, canRetry: boolean): void;
  clearPinState(roomId: string): void;
};

export const useChatStore = create<ChatUiState>(set => ({
  ready: false,
  accountId: null,
  workspace: 'messages',
  selectedRoomId: null,
  jumpToMessage: null,
  drafts: {},
  pending: createPendingSession('', 0),
  connection: initialConnection(0),
  storageError: null,
  stale: false,
  syncRebuilding: false,
  directoryComplete: false,
  guards: {},
  pinStates: {},
  startSession: (accountId, generation) => set({
    ready: false,
    accountId,
    workspace: 'messages',
    selectedRoomId: null,
    jumpToMessage: null,
    drafts: {},
    pending: createPendingSession(accountId, generation),
    connection: initialConnection(generation),
    storageError: null,
    stale: false,
    syncRebuilding: false,
    directoryComplete: false,
    guards: {},
    pinStates: {},
  }),
  markReady: () => set({ ready: true }),
  stopSession: () => set({
    ready: false,
    accountId: null,
    workspace: 'messages',
    selectedRoomId: null,
    jumpToMessage: null,
    drafts: {},
    pending: createPendingSession('', 0),
    connection: initialConnection(0),
    storageError: null,
    stale: false,
    syncRebuilding: false,
    directoryComplete: false,
    guards: {},
    pinStates: {},
  }),
  setWorkspace: workspace => set({ workspace }),
  setSelectedRoom: roomId => set({ selectedRoomId: roomId }),
  setJumpToMessage: target => set({ jumpToMessage: target }),
  setDraft: (roomId, value) => set(state => ({ drafts: { ...state.drafts, [roomId]: { text: value } } })),
  clearDraft: (roomId, expected) => set(state => {
    if (state.drafts[roomId] !== expected) return state;
    const drafts = { ...state.drafts };
    delete drafts[roomId];
    return { drafts };
  }),
  setPending: pending => set({ pending }),
  setConnection: connection => set({ connection }),
  setStorageError: storageError => set({ storageError }),
  setStale: stale => set({ stale }),
  setSyncRebuilding: syncRebuilding => set({ syncRebuilding }),
  setDirectoryComplete: directoryComplete => set({ directoryComplete }),
  setGuard: guard => set(state => ({ guards: { ...state.guards, [guard.key]: guard } })),
  failGuard: (key, message) => set(state => {
    const guard = state.guards[key];
    if (!guard) return {};
    return { guards: { ...state.guards, [key]: { ...guard, state: 'failed', message } } };
  }),
  clearGuard: key => set(state => {
    if (!(key in state.guards)) return {};
    const guards = { ...state.guards };
    delete guards[key];
    return { guards };
  }),
  setPinPending: (roomId, desiredPinned) => set(state => ({
    pinStates: { ...state.pinStates, [roomId]: { state: 'pending', desiredPinned } },
  })),
  setPinFailed: (roomId, desiredPinned, message, canRetry) => set(state => ({
    pinStates: {
      ...state.pinStates,
      [roomId]: { state: 'failed', desiredPinned, message, canRetry },
    },
  })),
  clearPinState: roomId => set(state => {
    if (!(roomId in state.pinStates)) return {};
    const pinStates = { ...state.pinStates };
    delete pinStates[roomId];
    return { pinStates };
  }),
}));
