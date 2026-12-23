import type { QueryClient } from '@tanstack/react-query';
import { desktop, type AuthUser, type RealtimeConnectResult, type RealtimeFrame } from '../../shared/api/desktop';
import {
  ChatApiError,
  addStickerFavorite as addStickerFavoriteRequest,
  addMember,
  createRoom as createRoomRequest,
  disbandRoom as disbandRoomRequest,
  getMessagesBySeq,
  getMessageSendStatus,
  getRoom,
  getSync,
  listAfterChange,
  listMembers,
  listMessages,
  markRead as markReadRequest,
  muteMember as muteMemberRequest,
  recallMessage as recallMessageRequest,
  removeMember as removeMemberRequest,
  removeStickerFavorite as removeStickerFavoriteRequest,
  sendMessage as sendMessageRequest,
  setMemberRole as setMemberRoleRequest,
  setRoomPin as setRoomPinRequest,
  setRoomMuteAll as setRoomMuteAllRequest,
  transferRoomOwnership as transferRoomOwnershipRequest,
  updateRoomProfile as updateRoomProfileRequest,
} from '../../shared/api/chat';
import type {
  ContactView,
  CreateRoomInput,
  MessageView,
  RoomDetail,
  RoomMemberPage,
  RoomPinView,
  RoomSummary,
  StickerFavoriteResult,
  StickerFavoriteView,
  SyncFriendRequestView,
  SyncResponse,
  UserBlockView,
} from '../../shared/api/chat-types';
import {
  isAfterChangePage,
  isMessagePage,
  isSyncResponse,
} from '../../shared/api/chat-validation';
import { MAX_MESSAGE_CONTENT_BYTES, utf8ByteLength } from '../../shared/lib/bytes';
import {
  isFileMessageContentType,
  isMessageContentType,
  parseFileMessageContent,
  type MessageContentType,
} from '../../shared/lib/file-content';
import { createClientMsgId } from '../../shared/lib/random-id';
import { isSnowflakeId } from '../../shared/lib/snowflake-id';
import { parseServerFrame, type CallView, type MessageCreatedData, type MessageUpdatedData } from '../../shared/realtime/protocol';
import { presenceRuntime } from '../presence/presence-runtime';
import { useChatStore } from './chat-store';
import { clearFileMetadataBatcher } from '../files/file-metadata';
import { clearMomentsForRelationSegments } from '../moments/cache';
import { CallSession } from '../rtc/call-session';
import {
  connectionClosed,
  connectionOpened,
  isProtocolBlocked,
  manualReconnect as manualReconnectState,
} from './model/connection';
import {
  applyAfterChangePage,
  applyAfterSeqPage,
  applyHistoryPage,
  applyMessageCreated,
  applyMessageEntity,
  applyMessageUpdated,
  emptyRoomMessages,
  messageFromCreated,
  sequenceGap,
  updatedMessage,
  type RoomMessagesData,
} from './model/messages';
import {
  applyPendingAck,
  beginPendingRetry,
  createPending,
  createPendingSession,
  isRetryableSendFailure,
  markPendingFailed,
  markPendingUnknown,
  pendingKey,
  reconcilePendingOfficial,
  removePending,
  type PendingRecord,
  type PendingState,
} from './model/pending';
import {
  emptyRecoveryBuffer,
  recoveryBufferOverflow,
  appendRecoveryFrame,
  type RecoveryBuffer,
} from './model/recovery-buffer';
import {
  applyControlEvent,
  applyCreatedToRoomSummary,
  applyReadToRoomSummary,
  applyUpdatedToRoomSummary,
  applyPinToRoomSummary,
  emptyMembers,
  mergeMembersPage,
  mergeRoomDirectory,
  replaceRoomDirectory,
  mergeRoomInfo,
  mergeRoomSummary,
  membersPageConflicts,
  roomInfoFromDetail,
  type ControlEvent,
  type MembersData,
  type RoomInfoData,
} from './model/rooms';
import {
  accumulateCollectionPage,
  acceptAfterChangePage,
  acceptSyncPage,
  emptyCollectionRound,
  emptyRoundDone,
  requirementSatisfied,
  roundDoneFromPage,
  beginAfterChangeRound,
  beginSyncRequest,
  canStartAfterChange,
  completeHistoryBaseline,
  emptyRoomRecovery,
  emptySyncProgress,
  failAfterChangePage,
  failSyncRequest,
  nextSyncLimit,
  nextSyncTick,
  observeRoomSummary,
  clearRoomContent,
  resetSyncProgress,
  AUTHORITATIVE_SEGMENTS,
  type AuthoritativeSegment,
  type CollectionRound,
  type RoomRecovery,
  type SyncCollectionSegment,
  type SyncProgress,
} from './model/sync';
import { deletePendingRecord, loadPendingSession, savePendingRecord } from './pending-store';
import { chatKeys } from './query-keys';

const SYNC_LIMIT = 50;
const HISTORY_LIMIT = 50;
const MEMBER_LIMIT = 50;
const MAX_SYNC_PAGES = 4;
const MAX_AFTER_CHANGE_PAGES = 4;
const MAX_AFTER_CHANGE_ROOMS = 2;
const MAX_INBOUND_QUEUE = 512;
const MAX_CONFIRM_ITERATIONS = 200;
const MAX_GAP_PAGES = 4;
const GAP_RETRY_BASE_MS = 1000;
const GAP_RETRY_MAX_MS = 30000;
const MAX_PENDING_RECONCILE_ROOMS = 4;

export type GroupWriteResult = { refreshError: ChatApiError | null };
export type GroupLeaveResult = { self: boolean; refreshError: ChatApiError | null };
export type PinWriteResult = {
  response: RoomPinView;
  applied: boolean;
  refreshError: ChatApiError | null;
};
export type StickerFavoriteAddResult = {
  response: StickerFavoriteResult;
  syncError: ChatApiError | null;
};

type PendingRequirementEntry = {
  id: number;
  notBeforeRound: number;
  segments: AuthoritativeSegment[];
  resolve: () => void;
  reject: (error: unknown) => void;
};

type RoundBuffers = {
  contacts: CollectionRound<ContactView>;
  friend_requests: CollectionRound<SyncFriendRequestView>;
  blocks: CollectionRound<UserBlockView>;
  sticker_favorites: CollectionRound<StickerFavoriteView>;
};

function emptyRoundBuffers(): RoundBuffers {
  return {
    contacts: emptyCollectionRound<ContactView>(),
    friend_requests: emptyCollectionRound<SyncFriendRequestView>(),
    blocks: emptyCollectionRound<UserBlockView>(),
    sticker_favorites: emptyCollectionRound<StickerFavoriteView>(),
  };
}

type QueuedInbound =
  | { kind: 'state'; event: RealtimeConnectResult }
  | { kind: 'frame'; event: RealtimeFrame };

function localError(code: string, message: string, status = 0): ChatApiError {
  return new ChatApiError({ code, message, status });
}

function protocolWriteError(): ChatApiError | null {
  if (isProtocolBlocked(useChatStore.getState().connection)) {
    return localError('protocol_mismatch', '当前客户端与服务版本不兼容，请更新后重试。');
  }
  return null;
}

function mapError(error: unknown): ChatApiError {
  if (error instanceof ChatApiError) return error;
  return localError('invalid_response', '服务返回了非预期响应。');
}

class ChatSession {
  private readonly user: AuthUser;
  private readonly queryClient: QueryClient;
  readonly calls: CallSession;
  readonly generation: number;
  private stopped = false;
  private startPromise: Promise<void> | null = null;
  private unsubscribers: Array<() => void> = [];
  private connectPending = false;
  private connectionId: string | null = null;
  private inboundQueue: QueuedInbound[] = [];
  private reconnectTimer: ReturnType<typeof setTimeout> | null = null;
  private calibrationTimer: ReturnType<typeof setTimeout> | null = null;
  private syncProgress: SyncProgress = emptySyncProgress();
  private syncInFlight: Promise<void> | null = null;
  private syncPageLimit = SYNC_LIMIT;
  private syncRoundId = 0;
  private roundOpen = false;
  private roundBuffers: RoundBuffers = emptyRoundBuffers();
  private roundDone = emptyRoundDone();
  private requirements: PendingRequirementEntry[] = [];
  private requirementSequence = 0;
  private confirmPump: Promise<void> | null = null;
  private directoryInitialized = false;
  private syncResetRooms: Record<string, RoomSummary> | null = null;
  private roomRecoveries = new Map<string, RoomRecovery>();
  private historyPromises = new Map<string, Promise<RoomMessagesData>>();
  private olderPromises = new Map<string, Promise<RoomMessagesData>>();
  private memberPromises = new Map<string, Promise<MembersData>>();
  private bufferingRooms = new Set<string>();
  private bufferMissedRooms = new Set<string>();
  private recoveryBuffer: RecoveryBuffer = emptyRecoveryBuffer();
  private roomVersions = new Map<string, number>();
  private afterChangeInFlight = new Set<string>();
  private afterChangePump: Promise<void> | null = null;
  private pendingInFlight = new Set<string>();
  private pendingChecks = new Set<string>();
  private gapInFlight = new Set<string>();
  private gapRooms = new Set<string>();
  private gapRetryTimers = new Map<string, ReturnType<typeof setTimeout>>();
  private gapRetryAttempts = new Map<string, number>();
  private pendingReconcileOffset = 0;
  private lastSyncSuccessAt = Date.now();

  constructor(user: AuthUser, queryClient: QueryClient, generation: number) {
    this.user = user;
    this.queryClient = queryClient;
    this.calls = new CallSession(user.id, queryClient);
    this.generation = generation;
  }

  matches(user: AuthUser, queryClient: QueryClient) {
    return this.user.id === user.id && this.queryClient === queryClient;
  }

  start(): Promise<void> {
    if (this.startPromise) return this.startPromise;
    this.startPromise = this.startInternal();
    return this.startPromise;
  }

  private async startInternal() {
    const store = useChatStore.getState();
    store.startSession(this.user.id, this.generation);
    presenceRuntime.start();
    this.queryClient.removeQueries({ queryKey: ['chat'] });
    await this.queryClient.cancelQueries({ queryKey: ['chat'] });
    if (this.stopped) return;
    this.subscribe();
    this.calls.refresh();
    this.lastSyncSuccessAt = Date.now();
    this.scheduleCalibration();
    void this.connect();
    try {
      const pending = await loadPendingSession(this.user.id, this.generation);
      if (this.stopped) return;
      useChatStore.getState().setPending(pending);
    } catch {
      if (this.stopped) return;
      useChatStore.getState().setStorageError('无法读取本地待发消息。');
    }
    if (this.stopped) return;
    useChatStore.getState().markReady();
  }

  stop() {
    if (this.stopped) return;
    this.stopped = true;
    this.calls.stop();
    this.rejectRequirements(localError('cancelled', '会话已结束。'));
    this.roundBuffers = emptyRoundBuffers();
    this.roundDone = emptyRoundDone();
    this.roundOpen = false;
    this.clearReconnectTimer();
    this.clearCalibrationTimer();
    for (const unsubscribe of this.unsubscribers) {
      try { unsubscribe(); } catch { /* IPC listener may already be gone. */ }
    }
    this.unsubscribers = [];
    this.connectionId = null;
    this.inboundQueue = [];
    this.bufferingRooms.clear();
    this.bufferMissedRooms.clear();
    this.recoveryBuffer = emptyRecoveryBuffer();
    this.roomRecoveries.clear();
    this.historyPromises.clear();
    this.olderPromises.clear();
    this.memberPromises.clear();
    this.afterChangeInFlight.clear();
    this.pendingInFlight.clear();
    this.pendingChecks.clear();
    this.clearAllGapState();
    clearFileMetadataBatcher();
    presenceRuntime.reset();
    void this.queryClient.cancelQueries({ queryKey: ['chat'] });
    this.queryClient.removeQueries({ queryKey: ['chat'] });
    void desktop().chat.realtime.disconnect().catch(() => {});
    useChatStore.getState().stopSession();
  }

  private subscribe() {
    const realtime = desktop().chat.realtime;
    this.unsubscribers.push(realtime.onState(event => this.onInboundState(event)));
    this.unsubscribers.push(realtime.onFrame(event => this.onInboundFrame(event)));
  }

  private clearReconnectTimer() {
    if (this.reconnectTimer) {
      clearTimeout(this.reconnectTimer);
      this.reconnectTimer = null;
    }
  }

  private clearCalibrationTimer() {
    if (this.calibrationTimer) {
      clearTimeout(this.calibrationTimer);
      this.calibrationTimer = null;
    }
  }

  private onInboundState(event: RealtimeConnectResult) {
    if (this.stopped || !event || typeof event.connectionId !== 'string') return;
    if (!this.connectionId) {
      this.queueInbound({ kind: 'state', event });
      return;
    }
    if (event.connectionId !== this.connectionId) return;
    this.applyInboundState(event);
  }

  private onInboundFrame(event: RealtimeFrame) {
    if (this.stopped || !event || typeof event.connectionId !== 'string' || typeof event.frame !== 'string') return;
    if (!this.connectionId) {
      this.queueInbound({ kind: 'frame', event });
      return;
    }
    if (event.connectionId !== this.connectionId) return;
    this.processFrame(event.frame);
  }

  private queueInbound(event: QueuedInbound) {
    if (this.inboundQueue.length >= MAX_INBOUND_QUEUE) this.inboundQueue.shift();
    this.inboundQueue.push(event);
  }

  private applyInboundState(event: RealtimeConnectResult) {
    if (event.state === 'open') {
      useChatStore.getState().setConnection(connectionOpened(useChatStore.getState().connection, this.generation));
      return;
    }
    if (event.state === 'closed' || event.state === 'error') {
      this.connectionId = null;
      this.inboundQueue = [];
      this.handleConnectionFailure(event.closeCode ?? (event.error?.code === 'unauthorized' ? 4401 : 1006));
    }
  }

  private async connect() {
    if (this.stopped || this.connectPending) return;
    this.connectPending = true;
    this.connectionId = null;
    this.inboundQueue = [];
    this.clearReconnectTimer();
    const current = useChatStore.getState().connection;
    if (current.status === 'idle') {
      useChatStore.getState().setConnection({ ...current, status: 'connecting', waitMs: null });
    }
    let result: RealtimeConnectResult;
    try {
      result = await desktop().chat.realtime.connect();
    } catch {
      if (!this.stopped) {
        this.connectPending = false;
        this.handleConnectionFailure(1006);
      }
      return;
    }
    this.connectPending = false;
    if (this.stopped) return;
    if (result.state === 'open') {
      this.connectionId = result.connectionId;
      presenceRuntime.connected(result.connectionId);
      useChatStore.getState().setConnection(connectionOpened(useChatStore.getState().connection, this.generation));
      this.clearReconnectTimer();
      const queued = this.inboundQueue;
      this.inboundQueue = [];
      for (const item of queued) {
        if (item.event.connectionId !== result.connectionId) continue;
        if (item.kind === 'state') this.applyInboundState(item.event);
        else this.processFrame(item.event.frame);
        if (!this.connectionId) break;
      }
      if (!this.connectionId) return;
      this.calls.refresh();
      void this.recoverNow();
      return;
    }
    this.connectionId = null;
    this.inboundQueue = [];
    this.handleConnectionFailure(result.closeCode ?? (result.error?.status === 401 ? 4401 : 1006));
  }

  private handleConnectionFailure(closeCode: number) {
    if (this.stopped) return;
    const next = connectionClosed(useChatStore.getState().connection, this.generation, closeCode, Math.random());
    useChatStore.getState().setConnection(next);
    if (next.status === 'terminal') {
      if (closeCode === 4401) void this.recheckAuth();
      return;
    }
    if (next.status === 'reconnecting' && next.waitMs !== null) {
      this.clearReconnectTimer();
      this.reconnectTimer = setTimeout(() => {
        this.reconnectTimer = null;
        if (this.stopped) return;
        if (useChatStore.getState().connection.status !== 'reconnecting') return;
        void this.connect();
      }, next.waitMs);
    }
  }

  private async recheckAuth() {
    if (this.stopped) return;
    try {
      const result = await desktop().auth.me();
      if (this.stopped) return;
      if (result.ok && !result.authenticated) {
        this.queryClient.setQueryData(['auth', 'me'], result);
      }
    } catch {
      // Keep the real terminal state; the auth gate observes the next explicit check.
    }
  }

  manualReconnect() {
    if (this.stopped) return;
    const next = manualReconnectState(useChatStore.getState().connection, this.generation);
    if (next === useChatStore.getState().connection) return;
    useChatStore.getState().setConnection(next);
    this.clearReconnectTimer();
    void this.connect();
  }

  private scheduleCalibration() {
    if (this.stopped) return;
    this.clearCalibrationTimer();
    const delay = Math.round(30000 * (0.8 + Math.random() * 0.4));
    this.calibrationTimer = setTimeout(() => {
      this.calibrationTimer = null;
      if (this.stopped) return;
      void this.calibrationTick();
    }, delay);
  }

  private async calibrationTick() {
    if (this.stopped) return;
    try {
      if (recoveryBufferOverflow(this.recoveryBuffer, Date.now()) === 'age') this.handleRecoveryOverflow();
      await this.runSyncActivation();
      await this.pumpAfterChange();
      await this.reconcileAcceptedPending();
      this.retryPendingGaps();
    } catch {
      // A failed calibration keeps the previous cursor; the next scheduled window retries.
    } finally {
      if (!this.stopped) {
        useChatStore.getState().setStale(Date.now() - this.lastSyncSuccessAt > 90000);
        this.scheduleCalibration();
      }
    }
  }

  private async recoverNow() {
    if (this.stopped) return;
    try {
      await this.runSyncActivation();
      await this.pumpAfterChange();
      await this.reconcileAcceptedPending();
      this.retryPendingGaps();
    } catch {
      // The next independent calibration retries with the preserved cursor.
    } finally {
      if (!this.stopped) {
        useChatStore.getState().setStale(Date.now() - this.lastSyncSuccessAt > 90000);
        this.scheduleCalibration();
      }
    }
  }

  private async runSyncActivation(): Promise<void> {
    if (this.stopped) throw localError('cancelled', '会话已结束。');
    if (this.syncInFlight) return this.syncInFlight;
    this.syncInFlight = (async () => {
      // Yield before the first await/return so the shared promise is assigned
      // before a synchronous completion can clear it in finally.
      await Promise.resolve();
      try {
        this.syncProgress = nextSyncTick(this.syncProgress);
        let resetAttempted = false;
        let pagesApplied = 0;
        for (let pageIndex = 0; pageIndex < MAX_SYNC_PAGES; pageIndex += 1) {
          const begun = beginSyncRequest(this.syncProgress);
          if (!begun) break;
          if (!this.roundOpen) {
            // A completed round's token starts a fresh full-enumeration round.
            this.syncRoundId += 1;
            this.roundOpen = true;
            this.roundBuffers = emptyRoundBuffers();
            this.roundDone = emptyRoundDone();
            this.syncPageLimit = SYNC_LIMIT;
          }
          this.syncProgress = begun;
          let page: SyncResponse | null = null;
          // Bounded per-page limit fallback: the same cursor stays in flight,
          // failed oversized responses never publish/advance anything, and only
          // the exact sync_response_too_large error triggers the reduction.
          for (let attempt = 0; attempt < 8; attempt += 1) {
            try {
              page = await getSync(begun.token ?? undefined, this.syncPageLimit);
              break;
            } catch (error) {
              const apiError = error instanceof ChatApiError ? error : null;
              if (apiError?.code === 'sync_response_too_large') {
                const smaller = nextSyncLimit(this.syncPageLimit);
                if (smaller !== null) {
                  this.syncPageLimit = smaller;
                  continue;
                }
                this.syncProgress = failSyncRequest(this.syncProgress);
                throw mapError(error);
              }
              this.syncProgress = failSyncRequest(this.syncProgress);
              if (apiError?.code === 'reset_required' &&
                  (apiError.resetScope === 'sync' || !apiError.resetScope) && !resetAttempted) {
                resetAttempted = true;
                this.syncProgress = resetSyncProgress(this.syncProgress);
                this.syncResetRooms = {};
                this.roundOpen = false;
                this.roundBuffers = emptyRoundBuffers();
                this.roundDone = emptyRoundDone();
                this.syncPageLimit = SYNC_LIMIT;
                useChatStore.getState().setSyncRebuilding(true);
                break;
              }
              throw mapError(error);
            }
          }
          if (page === null) continue;
          if (this.stopped) return;
          if (!isSyncResponse(page)) throw localError('invalid_response', '同步响应不符合约定。');
          this.applySyncPage(page);
          pagesApplied += 1;
          this.roundDone = roundDoneFromPage({
            token: page.token,
            controlHasMore: page.control.has_more,
            roomsHasMore: page.rooms.has_more,
            contactsHasMore: page.contacts.has_more,
            friendRequestsHasMore: page.friend_requests.has_more,
            blocksHasMore: page.blocks.has_more,
            stickerFavoritesHasMore: page.sticker_favorites.has_more,
          });
          this.syncProgress = acceptSyncPage(this.syncProgress, {
            token: page.token,
            controlHasMore: page.control.has_more,
            roomsHasMore: page.rooms.has_more,
            contactsHasMore: page.contacts.has_more,
            friendRequestsHasMore: page.friend_requests.has_more,
            blocksHasMore: page.blocks.has_more,
            stickerFavoritesHasMore: page.sticker_favorites.has_more,
          });
          if (!this.syncResetRooms) this.directoryInitialized = true;
          if (this.syncProgress.roundComplete && this.syncResetRooms) this.finishSyncRebuild();
          if (!this.syncResetRooms && this.roundDone.rooms) {
            useChatStore.getState().setDirectoryComplete(true);
          }
          this.resolveRequirements();
          if (this.syncProgress.roundComplete) {
            this.roundOpen = false;
            this.roundBuffers = emptyRoundBuffers();
            useChatStore.getState().setSyncRebuilding(false);
          }
          if (this.syncProgress.roundComplete) break;
        }
        if (this.stopped) return;
        if (pagesApplied > 0) {
          this.lastSyncSuccessAt = Date.now();
          useChatStore.getState().setStale(false);
        }
      } finally {
        this.syncInFlight = null;
      }
    })();
    return this.syncInFlight;
  }

  private getRooms(): Record<string, RoomSummary> {
    return this.queryClient.getQueryData<Record<string, RoomSummary>>(chatKeys.rooms) ?? {};
  }

  private setRooms(rooms: Record<string, RoomSummary>) {
    if (this.stopped) return;
    this.queryClient.setQueryData(chatKeys.rooms, rooms);
  }

  private applySyncPage(page: SyncResponse) {
    if (this.stopped) return;
    if (this.syncResetRooms) {
      const merged = mergeRoomDirectory(this.syncResetRooms, page.rooms.items);
      this.syncResetRooms = merged.rooms;
    } else {
      const oldRooms = this.getRooms();
      const merged = mergeRoomDirectory(oldRooms, page.rooms.items);
      let rooms = merged.rooms;
      const changedEpochs = new Set(merged.epochChanged);
      const accepted = new Set(merged.acceptedIds);
      for (const item of page.rooms.items) {
        if (!accepted.has(item.id)) continue;
        const previous = oldRooms[item.id];
        if (previous && changedEpochs.has(item.id)) this.dropRoomContent(item.id);
        else if (!previous) this.roomRecoveries.set(item.id, emptyRoomRecovery());
        const recovery = this.roomRecoveries.get(item.id) ?? emptyRoomRecovery();
        this.roomRecoveries.set(item.id, observeRoomSummary(recovery, item.last_change_seq));
      }
      for (const item of page.control.items) {
        const result = applyControlEvent(rooms, item as ControlEvent);
        rooms = result.rooms;
        if (result.removedRoomId) this.removeRoomRuntime(result.removedRoomId);
      }
      this.setRooms(rooms);
    }
    this.applyCollectionPages(page);
  }

  private applyCollectionPages(page: SyncResponse) {
    const contacts = accumulateCollectionPage(
      this.roundBuffers.contacts, page.contacts.items, page.contacts.has_more,
    );
    this.roundBuffers.contacts = contacts.state;
    if (contacts.completed) {
      this.queryClient.setQueryData(chatKeys.contacts, contacts.completed);
    }
    const requests = accumulateCollectionPage(
      this.roundBuffers.friend_requests, page.friend_requests.items, page.friend_requests.has_more,
    );
    this.roundBuffers.friend_requests = requests.state;
    if (requests.completed) {
      this.queryClient.setQueryData(chatKeys.friendRequests, requests.completed);
    }
    const blocks = accumulateCollectionPage(
      this.roundBuffers.blocks, page.blocks.items, page.blocks.has_more,
    );
    this.roundBuffers.blocks = blocks.state;
    if (blocks.completed) {
      this.queryClient.setQueryData(chatKeys.blocks, blocks.completed);
    }
    const favorites = accumulateCollectionPage(
      this.roundBuffers.sticker_favorites, page.sticker_favorites.items, page.sticker_favorites.has_more,
    );
    this.roundBuffers.sticker_favorites = favorites.state;
    if (favorites.completed) {
      this.queryClient.setQueryData(chatKeys.stickerFavorites, favorites.completed);
    }
  }

  private resolveRequirements() {
    if (this.requirements.length === 0) return;
    const remaining: PendingRequirementEntry[] = [];
    for (const requirement of this.requirements) {
      if (requirementSatisfied(
        { id: requirement.id, notBeforeRound: requirement.notBeforeRound, segments: requirement.segments },
        this.syncRoundId,
        this.roundDone,
      )) {
        requirement.resolve();
      } else {
        remaining.push(requirement);
      }
    }
    this.requirements = remaining;
  }

  private rejectRequirements(error: unknown) {
    if (this.requirements.length === 0) return;
    const apiError = error instanceof ChatApiError ? error : mapError(error);
    const pending = this.requirements;
    this.requirements = [];
    for (const requirement of pending) requirement.reject(apiError);
  }

  private finishSyncRebuild() {
    if (!this.syncResetRooms) return;
    const oldRooms = this.getRooms();
    const rebuilt = Object.values(this.syncResetRooms);
    const replaced = replaceRoomDirectory(oldRooms, rebuilt);
    for (const roomId of replaced.removedIds) this.removeRoomRuntime(roomId);
    for (const roomId of replaced.epochChanged) this.dropRoomContent(roomId);
    const accepted = new Set(replaced.acceptedIds);
    for (const room of rebuilt) {
      if (!accepted.has(room.id)) continue;
      const previous = oldRooms[room.id];
      if (!previous) this.roomRecoveries.set(room.id, emptyRoomRecovery());
      const recovery = this.roomRecoveries.get(room.id) ?? emptyRoomRecovery();
      this.roomRecoveries.set(room.id, observeRoomSummary(recovery, room.last_change_seq));
    }
    this.syncResetRooms = null;
    this.directoryInitialized = true;
    this.setRooms(replaced.rooms);
  }

  private roomVersion(roomId: string): number {
    return this.roomVersions.get(roomId) ?? 0;
  }

  private bumpRoomVersion(roomId: string) {
    this.roomVersions.set(roomId, this.roomVersion(roomId) + 1);
  }

  private removeRoomFrames(roomId: string) {
    const frames = this.recoveryBuffer.frames.filter(frame => frame.roomId !== roomId);
    this.recoveryBuffer = {
      frames,
      bytes: frames.reduce((total, frame) => total + utf8ByteLength(frame.frame), 0),
      oldestAt: frames.length === 0 ? null : Math.min(...frames.map(frame => frame.at)),
    };
  }

  private dropRoomContent(roomId: string) {
    this.bumpRoomVersion(roomId);
    this.resetGapState(roomId);
    this.historyPromises.delete(roomId);
    this.olderPromises.delete(roomId);
    this.bufferingRooms.delete(roomId);
    this.afterChangeInFlight.delete(roomId);
    this.removeRoomFrames(roomId);
    const recovery = this.roomRecoveries.get(roomId);
    if (recovery) this.roomRecoveries.set(roomId, clearRoomContent(recovery));
    this.queryClient.setQueryData(chatKeys.messages(roomId), emptyRoomMessages());
    this.queryClient.removeQueries({ queryKey: chatKeys.fileRoomPrefix(roomId) });
    void this.queryClient.invalidateQueries({ queryKey: chatKeys.messages(roomId) });
  }

  private removeRoomRuntime(roomId: string) {
    this.bumpRoomVersion(roomId);
    this.resetGapState(roomId);
    this.roomRecoveries.delete(roomId);
    this.historyPromises.delete(roomId);
    this.olderPromises.delete(roomId);
    this.bufferingRooms.delete(roomId);
    this.afterChangeInFlight.delete(roomId);
    this.removeRoomFrames(roomId);
    this.queryClient.removeQueries({ queryKey: chatKeys.messages(roomId) });
    this.queryClient.removeQueries({ queryKey: chatKeys.members(roomId) });
    this.queryClient.removeQueries({ queryKey: chatKeys.fileRoomPrefix(roomId) });
    useChatStore.getState().clearPinState(roomId);
    if (useChatStore.getState().selectedRoomId === roomId) useChatStore.getState().setSelectedRoom(null);
  }

  private clearAllGapState() {
    for (const timer of this.gapRetryTimers.values()) clearTimeout(timer);
    this.gapRetryTimers.clear();
    this.gapRetryAttempts.clear();
    this.gapRooms.clear();
    this.gapInFlight.clear();
  }

  private clearGapTimer(roomId: string) {
    const timer = this.gapRetryTimers.get(roomId);
    if (timer === undefined) return;
    clearTimeout(timer);
    this.gapRetryTimers.delete(roomId);
  }

  private resetGapState(roomId: string) {
    this.clearGapTimer(roomId);
    this.gapRetryAttempts.delete(roomId);
    this.gapRooms.delete(roomId);
  }

  private scheduleGapRetry(roomId: string) {
    if (this.stopped) return;
    if (this.gapRetryTimers.has(roomId)) return;
    this.gapRooms.add(roomId);
    const attempt = (this.gapRetryAttempts.get(roomId) ?? 0) + 1;
    this.gapRetryAttempts.set(roomId, attempt);
    const delay = Math.min(GAP_RETRY_MAX_MS, GAP_RETRY_BASE_MS * 2 ** Math.min(attempt - 1, 5));
    const timer = setTimeout(() => {
      this.gapRetryTimers.delete(roomId);
      if (this.stopped) return;
      this.maybeCatchUpGap(roomId);
    }, delay);
    this.gapRetryTimers.set(roomId, timer);
  }

  private retryPendingGaps() {
    for (const roomId of [...this.gapRooms]) this.maybeCatchUpGap(roomId);
  }

  private maybeCatchUpGap(roomId: string) {
    if (this.stopped) return;
    const current = this.queryClient.getQueryData<RoomMessagesData>(chatKeys.messages(roomId));
    if (!current?.initialized || !sequenceGap(current)) {
      this.resetGapState(roomId);
      return;
    }
    this.gapRooms.add(roomId);
    this.clearGapTimer(roomId);
    if (this.gapInFlight.has(roomId)) return;
    void this.catchUpGap(roomId);
  }

  private async catchUpGap(roomId: string) {
    if (this.stopped || this.gapInFlight.has(roomId)) return;
    this.gapInFlight.add(roomId);
    const version = this.roomVersion(roomId);
    const epoch = this.getRooms()[roomId]?.membership.membership_epoch;
    try {
      for (let pageIndex = 0; pageIndex < MAX_GAP_PAGES; pageIndex += 1) {
        const current = this.queryClient.getQueryData<RoomMessagesData>(chatKeys.messages(roomId));
        if (!current?.initialized) {
          this.resetGapState(roomId);
          return;
        }
        const gap = sequenceGap(current);
        if (!gap) {
          this.resetGapState(roomId);
          return;
        }
        const page = await listMessages(
          roomId,
          gap.afterSeq > 0 ? { afterSeq: gap.afterSeq, limit: HISTORY_LIMIT } : { limit: HISTORY_LIMIT },
        );
        if (this.stopped) return;
        if (this.roomVersion(roomId) !== version ||
            this.getRooms()[roomId]?.membership.membership_epoch !== epoch) {
          return;
        }
        if (!isMessagePage(page)) throw localError('invalid_response', '历史响应不符合约定。');
        const latest = this.queryClient.getQueryData<RoomMessagesData>(chatKeys.messages(roomId));
        if (!latest?.initialized) {
          this.resetGapState(roomId);
          return;
        }
        const nextData = applyAfterSeqPage(latest, page);
        if (nextData !== latest) this.queryClient.setQueryData(chatKeys.messages(roomId), nextData);
        this.reconcileOfficialMessages(roomId, page.items);
        const after = sequenceGap(nextData);
        if (!after) {
          this.resetGapState(roomId);
          return;
        }
        // No progress means the dependency could not provide the interval yet;
        // keep the gap pending instead of marking it permanently complete.
        if (after.afterSeq <= gap.afterSeq) break;
      }
      this.scheduleGapRetry(roomId);
    } catch (error) {
      if (this.stopped) return;
      const apiError = mapError(error);
      if (apiError.code === 'reset_required' || apiError.status === 403 || apiError.status === 404 ||
          apiError.code === 'room_not_found' || apiError.code === 'not_room_member') {
        this.resetGapState(roomId);
        this.dropRoomContent(roomId);
        return;
      }
      this.scheduleGapRetry(roomId);
    } finally {
      this.gapInFlight.delete(roomId);
    }
  }

  private handleRecoveryOverflow() {
    const lost = new Set(this.bufferingRooms);
    this.bufferingRooms.clear();
    this.recoveryBuffer = emptyRecoveryBuffer();
    for (const roomId of lost) this.bufferMissedRooms.add(roomId);
    useChatStore.getState().setStale(true);
  }

  private bufferRecoveryFrame(roomId: string, frame: string) {
    const result = appendRecoveryFrame(this.recoveryBuffer, {
      connectionId: this.connectionId ?? 'unknown',
      frame,
      at: Date.now(),
      roomId,
    });
    if (result.overflow) {
      this.handleRecoveryOverflow();
      return;
    }
    this.recoveryBuffer = result.buffer;
  }

  private processFrame(raw: string) {
    const frame = parseServerFrame(raw);
    if (!frame) return;
    if (frame.type === 'call.changed') {
      this.calls.receive(frame.data);
      return;
    }
    if (frame.type === 'message.created') {
      const roomId = frame.data.room_id;
      if (this.bufferingRooms.has(roomId)) {
        this.bufferRecoveryFrame(roomId, raw);
        return;
      }
      this.processMessageCreated(frame.data);
      return;
    }
    if (frame.type === 'message.updated') {
      const roomId = frame.data.room_id;
      if (this.bufferingRooms.has(roomId)) {
        this.bufferRecoveryFrame(roomId, raw);
        return;
      }
      this.processMessageUpdated(frame.data);
      return;
    }
    // `message.accepted` is only emitted for Gateway `message.send`; the
    // reference Web accepts over HTTP, so its ACK is correlated by that call.
  }

  private processMessageCreated(data: MessageCreatedData) {
    const rooms = this.getRooms();
    const summary = rooms[data.room_id];
    if (summary) {
      const next = applyCreatedToRoomSummary(summary, messageFromCreated(data), this.user.id);
      if (next !== summary) this.setRooms({ ...rooms, [data.room_id]: next });
    }
    const key = chatKeys.messages(data.room_id);
    const current = this.queryClient.getQueryData<RoomMessagesData>(key);
    if (current?.initialized) {
      const next = applyMessageCreated(current, data);
      if (next !== current) this.queryClient.setQueryData(key, next);
    }
    this.reconcileOfficialMessages(data.room_id, [messageFromCreated(data)]);
    this.maybeCatchUpGap(data.room_id);
  }

  private processMessageUpdated(data: MessageUpdatedData) {
    if (data.recalled_at) {
      this.queryClient.removeQueries({ queryKey: chatKeys.fileMessagePrefix(data.room_id, data.message_id) });
    }
    const rooms = this.getRooms();
    const summary = rooms[data.room_id];
    if (summary?.last_message?.id === data.message_id && data.message_version > summary.last_message.version) {
      const next = applyUpdatedToRoomSummary(summary, updatedMessage(summary.last_message, data));
      if (next !== summary) this.setRooms({ ...rooms, [data.room_id]: next });
    }
    const key = chatKeys.messages(data.room_id);
    const current = this.queryClient.getQueryData<RoomMessagesData>(key);
    if (current?.initialized) {
      const result = applyMessageUpdated(current, data);
      if (result.data !== current) this.queryClient.setQueryData(key, result.data);
    }
  }

  async ensureDirectory(): Promise<Record<string, RoomSummary>> {
    if (this.stopped) throw localError('cancelled', '会话已结束。');
    if (!this.directoryInitialized || !this.queryClient.getQueryData(chatKeys.rooms)) {
      await this.runSyncActivation();
    }
    if (this.stopped) throw localError('cancelled', '会话已结束。');
    const rooms = this.getRooms();
    if (this.syncResetRooms) throw localError('sync_in_progress', '正在重新同步会话。');
    return rooms;
  }

  private addRequirement(segments: AuthoritativeSegment[], notBeforeRound: number): Promise<void> {
    if (this.stopped) return Promise.reject(localError('cancelled', '会话已结束。'));
    return new Promise<void>((resolve, reject) => {
      const entry: PendingRequirementEntry = {
        id: ++this.requirementSequence,
        notBeforeRound,
        segments: [...new Set(segments)],
        resolve,
        reject,
      };
      this.requirements.push(entry);
      this.resolveRequirements();
      if (this.requirements.includes(entry)) this.startConfirmPump();
    });
  }

  private startConfirmPump() {
    if (this.confirmPump || this.stopped) return;
    this.confirmPump = (async () => {
      await Promise.resolve();
      try {
        for (let iteration = 0; iteration < MAX_CONFIRM_ITERATIONS; iteration += 1) {
          if (this.stopped || this.requirements.length === 0) break;
          if (this.syncInFlight) {
            await this.syncInFlight;
          } else {
            // A waiting authoritative write/collection may drive pages
            // continuously; the 4-page-per-tick budget is reset explicitly.
            this.syncProgress = nextSyncTick(this.syncProgress);
            await this.runSyncActivation();
          }
          this.resolveRequirements();
        }
        if (!this.stopped && this.requirements.length > 0) {
          this.rejectRequirements(localError('sync_incomplete', '同步尚未完成，请稍后重试。'));
        }
      } catch (error) {
        this.rejectRequirements(error);
      } finally {
        this.confirmPump = null;
      }
    })();
  }

  // Called by the collection Query functions on first load / retry. It uses the
  // current open round when possible, otherwise starts the next complete round.
  ensureCollection(segment: SyncCollectionSegment): Promise<void> {
    if (this.stopped) return Promise.reject(localError('cancelled', '会话已结束。'));
    if (!AUTHORITATIVE_SEGMENTS.includes(segment)) {
      return Promise.reject(localError('invalid_request', '未知集合。', 400));
    }
    const notBeforeRound = this.roundOpen ? this.syncRoundId : this.syncRoundId + 1;
    return this.addRequirement([segment], notBeforeRound);
  }

  // Called after a committed write. Only a round whose first request starts
  // after this call may satisfy the requirement.
  confirmAuthoritative(segments: AuthoritativeSegment[]): Promise<void> {
    const cleaned = [...new Set(segments)];
    for (const segment of cleaned) {
      if (!AUTHORITATIVE_SEGMENTS.includes(segment)) {
        return Promise.reject(localError('invalid_request', '未知集合。', 400));
      }
    }
    // Relationship changes invalidate every Social view immediately. Reuse of
    // a cached friend's text/counters/cover would bypass the server-side
    // privacy decision until the next stale window.
    clearMomentsForRelationSegments(this.queryClient, cleaned);
    if (cleaned.length === 0) return Promise.resolve();
    return this.addRequirement(cleaned, this.syncRoundId + 1);
  }

  async loadMessages(roomId: string): Promise<RoomMessagesData> {
    if (this.stopped) throw localError('cancelled', '会话已结束。');
    const key = chatKeys.messages(roomId);
    const current = this.queryClient.getQueryData<RoomMessagesData>(key);
    if (current?.initialized) return current;
    const pending = this.historyPromises.get(roomId);
    if (pending) return pending;
    const promise = this.loadInitialHistory(roomId);
    this.historyPromises.set(roomId, promise);
    try {
      return await promise;
    } finally {
      if (this.historyPromises.get(roomId) === promise) this.historyPromises.delete(roomId);
    }
  }

  async jumpToMessage(roomId: string, messageId: string, sequence: number) {
    await this.loadMessages(roomId);
    const version = this.roomVersion(roomId);
    const page = await getMessagesBySeq(roomId, [sequence]);
    if (this.stopped || this.roomVersion(roomId) !== version || !this.getRooms()[roomId]) {
      throw localError('room_not_found', '该会话已不可查看。');
    }
    const message = page.messages.find(item => item.id === messageId && item.room_id === roomId &&
      item.room_seq === sequence && item.recalled_at === null);
    if (!message) throw localError('message_not_found', '这条消息已不可查看。');
    this.queryClient.setQueryData<RoomMessagesData>(chatKeys.messages(roomId), current =>
      applyMessageEntity(current ?? emptyRoomMessages(), message));
    useChatStore.getState().setSelectedRoom(roomId);
    useChatStore.getState().setJumpToMessage({ roomId, messageId });
    useChatStore.getState().setWorkspace('messages');
  }

  private async loadInitialHistory(roomId: string): Promise<RoomMessagesData> {
    const summary = this.getRooms()[roomId];
    if (!summary) throw localError('room_not_found', '会话不存在。');
    const version = this.roomVersion(roomId);
    const epoch = summary.membership.membership_epoch;
    let recovery = this.roomRecoveries.get(roomId) ?? emptyRoomRecovery();
    recovery = observeRoomSummary(recovery, summary.last_change_seq);
    const triggerSeq = recovery.summaryChangeSeq;
    this.roomRecoveries.set(roomId, recovery);
    this.bufferingRooms.add(roomId);
    try {
      const page = await listMessages(roomId, { limit: HISTORY_LIMIT });
      if (this.stopped) throw localError('cancelled', '会话已结束。');
      const currentSummary = this.getRooms()[roomId];
      if (!currentSummary || currentSummary.membership.membership_epoch !== epoch ||
          this.roomVersion(roomId) !== version) {
        throw localError('cancelled', '房间内容已重置。');
      }
      if (!isMessagePage(page)) throw localError('invalid_response', '历史响应不符合约定。');
      const nextData = applyHistoryPage(emptyRoomMessages(), page, 'replace', {
        joinSeq: summary.membership.join_seq,
      });
      const key = chatKeys.messages(roomId);
      this.queryClient.setQueryData(key, nextData);
      const latestRecovery = this.roomRecoveries.get(roomId) ?? recovery;
      this.roomRecoveries.set(roomId, completeHistoryBaseline(latestRecovery, page.change_token, triggerSeq));
      this.reconcileOfficialMessages(roomId, page.items);
      this.bufferingRooms.delete(roomId);
      const buffered = this.recoveryBuffer.frames.filter(frame => frame.roomId === roomId);
      this.removeRoomFrames(roomId);
      for (const frame of buffered) this.processFrame(frame.frame);
      if (this.bufferMissedRooms.delete(roomId)) {
        void this.pumpAfterChange();
      } else if (canStartAfterChange(this.roomRecoveries.get(roomId) ?? emptyRoomRecovery())) {
        void this.pumpAfterChange();
      }
      this.maybeCatchUpGap(roomId);
      return this.queryClient.getQueryData<RoomMessagesData>(key) ?? nextData;
    } finally {
      this.bufferingRooms.delete(roomId);
      if (!this.bufferMissedRooms.has(roomId)) this.removeRoomFrames(roomId);
    }
  }

  async loadOlder(roomId: string): Promise<RoomMessagesData> {
    if (this.stopped) throw localError('cancelled', '会话已结束。');
    const key = chatKeys.messages(roomId);
    const current = this.queryClient.getQueryData<RoomMessagesData>(key);
    if (!current?.initialized || !current.hasMoreOlder || current.nextBeforeSeq === null) return current ?? emptyRoomMessages();
    const pending = this.olderPromises.get(roomId);
    if (pending) return pending;
    const promise = (async () => {
      const version = this.roomVersion(roomId);
      const page = await listMessages(roomId, { beforeSeq: current.nextBeforeSeq ?? undefined, limit: HISTORY_LIMIT });
      if (this.stopped) throw localError('cancelled', '会话已结束。');
      if (this.roomVersion(roomId) !== version) throw localError('cancelled', '房间内容已重置。');
      if (!isMessagePage(page)) throw localError('invalid_response', '历史响应不符合约定。');
      const latest = this.queryClient.getQueryData<RoomMessagesData>(key);
      if (!latest?.initialized) throw localError('cancelled', '房间内容已重置。');
      const nextData = applyHistoryPage(latest, page, 'older');
      this.queryClient.setQueryData(key, nextData);
      this.reconcileOfficialMessages(roomId, page.items);
      return nextData;
    })();
    this.olderPromises.set(roomId, promise);
    try {
      return await promise;
    } finally {
      if (this.olderPromises.get(roomId) === promise) this.olderPromises.delete(roomId);
    }
  }

  private async pumpAfterChange(): Promise<void> {
    if (this.stopped) return;
    if (this.afterChangePump) return this.afterChangePump;
    this.afterChangePump = (async () => {
      // A no-candidate pump may complete without an await; yield so finally
      // cannot clear the field before this assignment completes.
      await Promise.resolve();
      let pagesUsed = 0;
      const roomsUsed = new Set<string>();
      try {
        while (pagesUsed < MAX_AFTER_CHANGE_PAGES) {
          let candidate: string | null = null;
          for (const [roomId, recovery] of this.roomRecoveries) {
            if (this.afterChangeInFlight.has(roomId)) continue;
            if (!recovery.contentLoaded || !recovery.contentToken) continue;
            if (!recovery.active && !canStartAfterChange(recovery)) continue;
            if (!roomsUsed.has(roomId) && roomsUsed.size >= MAX_AFTER_CHANGE_ROOMS) continue;
            candidate = roomId;
            break;
          }
          if (!candidate) break;
          const roomId = candidate;
          const initialRecovery = this.roomRecoveries.get(roomId);
          if (!initialRecovery) continue;
          let recovery = initialRecovery;
          if (!recovery.active) {
            const begun = beginAfterChangeRound(recovery);
            if (!begun) continue;
            recovery = begun;
            this.roomRecoveries.set(roomId, recovery);
          }
          const token = recovery.contentToken;
          if (!token) {
            this.dropRoomContent(roomId);
            continue;
          }
          roomsUsed.add(roomId);
          this.afterChangeInFlight.add(roomId);
          pagesUsed += 1;
          const version = this.roomVersion(roomId);
          const epoch = this.getRooms()[roomId]?.membership.membership_epoch;
          try {
            const page = await listAfterChange(roomId, token, SYNC_LIMIT);
            if (this.stopped) return;
            if (!isAfterChangePage(page)) throw localError('invalid_response', '变更响应不符合约定。');
            if (this.roomVersion(roomId) !== version ||
                this.getRooms()[roomId]?.membership.membership_epoch !== epoch) {
              continue;
            }
            const key = chatKeys.messages(roomId);
            const current = this.queryClient.getQueryData<RoomMessagesData>(key);
            if (!current?.initialized) {
              this.dropRoomContent(roomId);
              continue;
            }
            const nextData = applyAfterChangePage(current, page);
            this.queryClient.setQueryData(key, nextData);
            this.reconcileOfficialMessages(roomId, page.items);
            this.maybeCatchUpGap(roomId);
            const latest = this.roomRecoveries.get(roomId) ?? recovery;
            this.roomRecoveries.set(roomId, acceptAfterChangePage(latest, page.has_more, page.next));
          } catch (error) {
            const latest = this.roomRecoveries.get(roomId) ?? recovery;
            const apiError = mapError(error);
            if ((apiError.code === 'reset_required' && (apiError.resetScope === 'room' || !apiError.resetScope)) ||
                apiError.code === 'invalid_cursor' || apiError.status === 403 || apiError.status === 404) {
              this.dropRoomContent(roomId);
            } else {
              this.roomRecoveries.set(roomId, failAfterChangePage(latest));
              break;
            }
          } finally {
            this.afterChangeInFlight.delete(roomId);
          }
        }
      } finally {
        this.afterChangePump = null;
      }
    })();
    return this.afterChangePump;
  }

  private reconcileOfficialMessages(roomId: string, messages: MessageView[]) {
    for (const message of messages) {
      const pending = useChatStore.getState().pending;
      const next = reconcilePendingOfficial(pending, this.generation, {
        room_id: message.room_id,
        client_msg_id: message.client_msg_id,
        sender_id: message.sender_id,
        message_id: message.id,
      });
      if (next === pending) continue;
      useChatStore.getState().setPending(next);
      void this.deletePendingFromStorage(roomId, message.client_msg_id);
    }
  }

  // Bounded reconciliation for accepted-but-not-yet-matched pending records.
  // Runs on reconnect/calibration (not per frame): the official message may
  // have arrived while the push was missing. A failed read never removes or
  // fails the record; the next window retries.
  private async reconcileAcceptedPending(): Promise<void> {
    if (this.stopped) return;
    const pending = useChatStore.getState().pending;
    const roomSet = new Set<string>();
    for (const record of Object.values(pending.records)) {
      if (record.status === 'acked') roomSet.add(record.roomId);
    }
    const rooms = [...roomSet].sort();
    if (rooms.length === 0) {
      this.pendingReconcileOffset = 0;
      return;
    }
    const start = this.pendingReconcileOffset % rooms.length;
    const ordered = [...rooms.slice(start), ...rooms.slice(0, start)];
    const selected = ordered.slice(0, MAX_PENDING_RECONCILE_ROOMS);
    this.pendingReconcileOffset = rooms.length > selected.length
      ? (start + selected.length) % rooms.length
      : 0;
    for (const roomId of selected) {
      if (this.stopped) return;
      const summary = this.getRooms()[roomId];
      if (!summary || summary.status !== 'active' || this.gapInFlight.has(roomId)) continue;
      const version = this.roomVersion(roomId);
      const epoch = summary.membership.membership_epoch;
      try {
        const current = this.queryClient.getQueryData<RoomMessagesData>(chatKeys.messages(roomId));
        if (current?.initialized) {
          const gap = sequenceGap(current);
          const afterSeq = gap ? gap.afterSeq : current.contiguousSeq;
          const page = await listMessages(
            roomId,
            afterSeq > 0 ? { afterSeq, limit: HISTORY_LIMIT } : { limit: HISTORY_LIMIT },
          );
          if (this.stopped) return;
          if (this.roomVersion(roomId) !== version ||
              this.getRooms()[roomId]?.membership.membership_epoch !== epoch) continue;
          if (!isMessagePage(page)) continue;
          const latest = this.queryClient.getQueryData<RoomMessagesData>(chatKeys.messages(roomId));
          if (!latest?.initialized) continue;
          const nextData = applyAfterSeqPage(latest, page);
          if (nextData !== latest) this.queryClient.setQueryData(chatKeys.messages(roomId), nextData);
          this.reconcileOfficialMessages(roomId, page.items);
          this.maybeCatchUpGap(roomId);
        } else {
          const page = await listMessages(roomId, { limit: HISTORY_LIMIT });
          if (this.stopped) return;
          if (this.roomVersion(roomId) !== version ||
              this.getRooms()[roomId]?.membership.membership_epoch !== epoch) continue;
          if (!isMessagePage(page)) continue;
          this.reconcileOfficialMessages(roomId, page.items);
        }
      } catch {
        // Retried by a later reconnect/calibration window.
      }
    }
  }

  private async deletePendingFromStorage(roomId: string, clientMsgId: string) {
    try {
      await deletePendingRecord(this.user.id, roomId, clientMsgId);
    } catch {
      if (!this.stopped) useChatStore.getState().setStorageError('已确认的消息无法从本地待发记录中移除。');
    }
  }

  private applyRoomDetail(detail: RoomDetail) {
    if (this.stopped) return;
    const roomId = detail.id;
    const rooms = this.getRooms();
    const existing = rooms[roomId];
    const merged = mergeRoomSummary(existing, detail);
    if (merged.accepted) {
      if (existing && merged.epochChanged) this.dropRoomContent(roomId);
      else if (!existing) this.roomRecoveries.set(roomId, emptyRoomRecovery());
      const recovery = this.roomRecoveries.get(roomId) ?? emptyRoomRecovery();
      this.roomRecoveries.set(roomId, observeRoomSummary(recovery, merged.summary.last_change_seq));
      this.setRooms({ ...this.getRooms(), [roomId]: merged.summary });
    }
    const info = roomInfoFromDetail(detail);
    const previousInfo = this.queryClient.getQueryData<RoomInfoData>(chatKeys.roomInfo(roomId));
    this.queryClient.setQueryData(chatKeys.roomInfo(roomId), mergeRoomInfo(previousInfo, info));
  }

  private async fetchRoomDetail(roomId: string): Promise<RoomDetail> {
    const detail = await getRoom(roomId);
    if (this.stopped) throw localError('cancelled', '会话已结束。');
    this.applyRoomDetail(detail);
    return detail;
  }

  async loadRoomInfo(roomId: string): Promise<RoomInfoData> {
    if (this.stopped) throw localError('cancelled', '会话已结束。');
    const detail = await this.fetchRoomDetail(roomId);
    const info = this.queryClient.getQueryData<RoomInfoData>(chatKeys.roomInfo(roomId));
    return info ?? roomInfoFromDetail(detail);
  }

  async refreshRoomState(roomId: string): Promise<void> {
    if (this.stopped) throw localError('cancelled', '会话已结束。');
    await this.fetchRoomDetail(roomId);
    await this.ensureMember(roomId, true);
  }

  private async fetchMembersFirstPage(roomId: string): Promise<RoomMemberPage> {
    let page = await listMembers(roomId, undefined, MEMBER_LIMIT);
    if (this.stopped) throw localError('cancelled', '会话已结束。');
    for (let attempt = 0; attempt < 2; attempt += 1) {
      const summary = this.getRooms()[roomId];
      if (!summary || summary.acl_version === page.acl_version) break;
      try {
        await this.fetchRoomDetail(roomId);
      } catch {
        // The member page remains valid for display; a later detail retry converges.
      }
      if (this.stopped) throw localError('cancelled', '会话已结束。');
      const updated = this.getRooms()[roomId];
      if (updated && updated.acl_version === page.acl_version) break;
      page = await listMembers(roomId, undefined, MEMBER_LIMIT);
      if (this.stopped) throw localError('cancelled', '会话已结束。');
    }
    return page;
  }

  async ensureMember(roomId: string, fresh = false): Promise<MembersData> {
    if (this.stopped) throw localError('cancelled', '会话已结束。');
    const key = chatKeys.members(roomId);
    const current = this.queryClient.getQueryData<MembersData>(key);
    if (!fresh && current?.initialized) return current;
    const pending = this.memberPromises.get(roomId);
    if (pending) return pending;
    const promise = (async () => {
      const page = await this.fetchMembersFirstPage(roomId);
      if (this.stopped) throw localError('cancelled', '会话已结束。');
      const next = mergeMembersPage(emptyMembers(), page, 'first');
      this.queryClient.setQueryData(key, next);
      return next;
    })();
    this.memberPromises.set(roomId, promise);
    try {
      return await promise;
    } finally {
      if (this.memberPromises.get(roomId) === promise) this.memberPromises.delete(roomId);
    }
  }

  async loadMoreMembers(roomId: string): Promise<MembersData> {
    if (this.stopped) throw localError('cancelled', '会话已结束。');
    const key = chatKeys.members(roomId);
    const current = await this.ensureMember(roomId);
    if (!current.hasMore || current.nextCursor === null) return current;
    const page = await listMembers(roomId, current.nextCursor, MEMBER_LIMIT);
    if (this.stopped) throw localError('cancelled', '会话已结束。');
    if (membersPageConflicts(current, page)) {
      // Never mix pages from different ACL versions: discard collected pages
      // and reload the room detail plus the first member page.
      try {
        await this.refreshRoomState(roomId);
      } catch {
        // Surface the conflict even when the refresh also fails.
      }
      throw localError('acl_version_conflict', '群状态已变化，请刷新后重试。', 409);
    }
    const next = mergeMembersPage(current, page, 'next');
    this.queryClient.setQueryData(key, next);
    return next;
  }

  async markRead(roomId: string, lastReadSeq: number) {
    if (this.stopped) return;
    const rooms = this.getRooms();
    const summary = rooms[roomId];
    if (!summary || lastReadSeq <= summary.membership.last_read_seq) return;
    const result = await markReadRequest(roomId, lastReadSeq);
    if (this.stopped) return;
    const latest = this.getRooms()[roomId];
    if (!latest) return;
    this.setRooms({
      ...this.getRooms(),
      [roomId]: applyReadToRoomSummary(latest, result.last_read_seq),
    });
  }

  async recallMessage(roomId: string, messageId: string) {
    const blocked = protocolWriteError();
    if (blocked) throw blocked;
    if (this.stopped) throw localError('cancelled', '会话已结束。');
    const updated = await recallMessageRequest(roomId, messageId);
    if (this.stopped) return updated;
    this.queryClient.removeQueries({ queryKey: chatKeys.fileMessagePrefix(roomId, messageId) });
    const messages = this.queryClient.getQueryData<RoomMessagesData>(chatKeys.messages(roomId));
    if (messages?.initialized) {
      this.queryClient.setQueryData(chatKeys.messages(roomId), applyMessageEntity(messages, updated));
    }
    const rooms = this.getRooms();
    const summary = rooms[roomId];
    if (summary) {
      const next = applyUpdatedToRoomSummary(summary, updated);
      if (next !== summary) this.setRooms({ ...rooms, [roomId]: next });
    }
    return updated;
  }

  async createRoom(input: CreateRoomInput): Promise<RoomDetail> {
    const blocked = protocolWriteError();
    if (blocked) throw blocked;
    if (this.stopped) throw localError('cancelled', '会话已结束。');
    const detail = await createRoomRequest(input);
    if (this.stopped) return detail;
    this.applyRoomDetail(detail);
    return detail;
  }

  private async refreshMembersAfterAclWrite(roomId: string): Promise<ChatApiError | null> {
    try {
      await this.ensureMember(roomId, true);
      return null;
    } catch (error) {
      return mapError(error);
    }
  }

  async addRoomMember(roomId: string, userId: string): Promise<GroupWriteResult> {
    const blocked = protocolWriteError();
    if (blocked) throw blocked;
    if (this.stopped) throw localError('cancelled', '会话已结束。');
    await addMember(roomId, userId);
    if (this.stopped) return { refreshError: null };
    return { refreshError: await this.refreshMembersAfterAclWrite(roomId) };
  }

  async removeRoomMember(roomId: string, userId: string, expectedEpoch: number): Promise<GroupLeaveResult> {
    const blocked = protocolWriteError();
    if (blocked) throw blocked;
    if (this.stopped) throw localError('cancelled', '会话已结束。');
    const self = userId === this.user.id;
    await removeMemberRequest(roomId, userId, expectedEpoch);
    if (this.stopped) return { self, refreshError: null };
    if (self) {
      // The room leaves the directory only after a post-mutation sync round
      // delivers the control event; never delete the authoritative room locally.
      try {
        await this.confirmAuthoritative(['control', 'rooms']);
        return { self, refreshError: null };
      } catch (error) {
        return { self, refreshError: mapError(error) };
      }
    }
    return { self, refreshError: await this.refreshMembersAfterAclWrite(roomId) };
  }

  async muteRoomMember(roomId: string, userId: string, expectedEpoch: number, mutedUntil: string | null): Promise<GroupWriteResult> {
    const blocked = protocolWriteError();
    if (blocked) throw blocked;
    if (this.stopped) throw localError('cancelled', '会话已结束。');
    await muteMemberRequest(roomId, userId, expectedEpoch, mutedUntil);
    if (this.stopped) return { refreshError: null };
    return { refreshError: await this.refreshMembersAfterAclWrite(roomId) };
  }

  async setRoomMemberRole(
    roomId: string,
    userId: string,
    role: 'admin' | 'member',
    expectedEpoch: number,
  ): Promise<GroupWriteResult> {
    const blocked = protocolWriteError();
    if (blocked) throw blocked;
    return this.setRoomMemberRoleUnlocked(roomId, userId, role, expectedEpoch);
  }

  private async setRoomMemberRoleUnlocked(
    roomId: string,
    userId: string,
    role: 'admin' | 'member',
    expectedEpoch: number,
  ): Promise<GroupWriteResult> {
    if (this.stopped) throw localError('cancelled', '会话已结束。');
    await setMemberRoleRequest(roomId, userId, role, expectedEpoch);
    if (this.stopped) return { refreshError: null };
    return { refreshError: await this.refreshMembersAfterAclWrite(roomId) };
  }

  async updateRoomProfile(
    roomId: string,
    input: { expectedProfileVersion: number; name?: string; announcement?: string; avatarFileId?: string | null },
  ): Promise<RoomDetail> {
    const blocked = protocolWriteError();
    if (blocked) throw blocked;
    return this.updateRoomProfileUnlocked(roomId, input);
  }

  private async updateRoomProfileUnlocked(
    roomId: string,
    input: { expectedProfileVersion: number; name?: string; announcement?: string; avatarFileId?: string | null },
  ): Promise<RoomDetail> {
    if (this.stopped) throw localError('cancelled', '会话已结束。');
    const detail = await updateRoomProfileRequest(roomId, input);
    if (this.stopped) return detail;
    this.applyRoomDetail(detail);
    return detail;
  }

  async addStickerFavorite(
    fileId: string,
    sourceMessageId?: string,
  ): Promise<StickerFavoriteAddResult> {
    if (this.stopped) throw localError('cancelled', '会话已结束。');
    const blocked = protocolWriteError();
    if (blocked) throw blocked;
    let response: StickerFavoriteResult;
    try {
      response = await addStickerFavoriteRequest(fileId, sourceMessageId);
    } catch (error) {
      if (error instanceof ChatApiError && error.code === 'sticker_favorite_version_conflict') {
        void this.confirmAuthoritative(['sticker_favorites']).catch(() => {});
      }
      throw error;
    }
    let syncError: ChatApiError | null = null;
    try {
      await this.confirmAuthoritative(['sticker_favorites']);
    } catch (error) {
      syncError = mapError(error);
    }
    return { response, syncError };
  }

  async removeStickerFavorite(fileId: string): Promise<{ syncError: ChatApiError | null }> {
    if (this.stopped) throw localError('cancelled', '会话已结束。');
    const blocked = protocolWriteError();
    if (blocked) throw blocked;
    try {
      await removeStickerFavoriteRequest(fileId);
    } catch (error) {
      if (error instanceof ChatApiError && error.code === 'sticker_favorite_version_conflict') {
        void this.confirmAuthoritative(['sticker_favorites']).catch(() => {});
      }
      throw error;
    }
    let syncError: ChatApiError | null = null;
    try {
      await this.confirmAuthoritative(['sticker_favorites']);
    } catch (error) {
      syncError = mapError(error);
    }
    return { syncError };
  }

  async transferRoomOwnership(
    roomId: string,
    targetUserId: string,
    expectedAclVersion: number,
  ): Promise<{ detail: RoomDetail; refreshError: ChatApiError | null }> {
    const blocked = protocolWriteError();
    if (blocked) throw blocked;
    return this.transferRoomOwnershipUnlocked(roomId, targetUserId, expectedAclVersion);
  }

  private async transferRoomOwnershipUnlocked(
    roomId: string,
    targetUserId: string,
    expectedAclVersion: number,
  ): Promise<{ detail: RoomDetail; refreshError: ChatApiError | null }> {
    if (this.stopped) throw localError('cancelled', '会话已结束。');
    const detail = await transferRoomOwnershipRequest(roomId, targetUserId, expectedAclVersion);
    if (this.stopped) return { detail, refreshError: null };
    this.applyRoomDetail(detail);
    return { detail, refreshError: await this.refreshMembersAfterAclWrite(roomId) };
  }

  async setRoomMuteAll(
    roomId: string,
    muteAll: boolean,
    expectedAclVersion: number,
  ): Promise<{ detail: RoomDetail; refreshError: ChatApiError | null }> {
    const blocked = protocolWriteError();
    if (blocked) throw blocked;
    return this.setRoomMuteAllUnlocked(roomId, muteAll, expectedAclVersion);
  }

  private async setRoomMuteAllUnlocked(
    roomId: string,
    muteAll: boolean,
    expectedAclVersion: number,
  ): Promise<{ detail: RoomDetail; refreshError: ChatApiError | null }> {
    if (this.stopped) throw localError('cancelled', '会话已结束。');
    const detail = await setRoomMuteAllRequest(roomId, muteAll, expectedAclVersion);
    if (this.stopped) return { detail, refreshError: null };
    this.applyRoomDetail(detail);
    return { detail, refreshError: await this.refreshMembersAfterAclWrite(roomId) };
  }

  async disbandRoom(roomId: string, expectedAclVersion: number): Promise<GroupWriteResult> {
    const blocked = protocolWriteError();
    if (blocked) throw blocked;
    if (this.stopped) throw localError('cancelled', '会话已结束。');
    await disbandRoomRequest(roomId, expectedAclVersion);
    if (this.stopped) return { refreshError: null };
    try {
      await this.confirmAuthoritative(['control', 'rooms']);
      return { refreshError: null };
    } catch (error) {
      return { refreshError: mapError(error) };
    }
  }

  async setRoomPin(roomId: string, pinned: boolean): Promise<PinWriteResult> {
    const blocked = protocolWriteError();
    if (blocked) throw blocked;
    if (this.stopped) throw localError('cancelled', '会话已结束。');
    const response = await setRoomPinRequest(roomId, pinned);
    if (this.stopped) return { response, applied: false, refreshError: null };
    const summary = this.getRooms()[roomId];
    let applied = false;
    if (summary) {
      const merged = applyPinToRoomSummary(summary, response);
      if (merged.accepted) {
        if (merged.summary !== summary) {
          this.setRooms({ ...this.getRooms(), [roomId]: merged.summary });
        }
        applied = true;
      }
    }
    // Converge the complete directory after the committed target-state write;
    // a lost response is safe to retry manually because PUT pin is idempotent.
    let refreshError: ChatApiError | null = null;
    try {
      await this.confirmAuthoritative(['rooms']);
    } catch (error) {
      refreshError = mapError(error);
    }
    return { response, applied, refreshError };
  }

  private updatePending(updater: (state: PendingState) => PendingState): boolean {
    if (this.stopped) return false;
    let changed = false;
    useChatStore.setState(state => {
      const next = updater(state.pending);
      if (next === state.pending) return {};
      changed = true;
      return { pending: next };
    });
    return changed;
  }

  private async cleanupPendingIfGone(roomId: string, clientMsgId: string) {
    if (this.stopped) return;
    if (useChatStore.getState().pending.records[pendingKey(roomId, clientMsgId)]) return;
    try {
      await deletePendingRecord(this.user.id, roomId, clientMsgId);
    } catch {
      if (!this.stopped) useChatStore.getState().setStorageError('本地待发记录无法清理。');
    }
  }

  private async saveTransition(record: PendingRecord, failureMessage: string) {
    try {
      await savePendingRecord(record);
    } catch {
      if (!this.stopped) useChatStore.getState().setStorageError(failureMessage);
    }
  }

  private async sendPending(record: PendingRecord) {
    if (this.stopped) return;
    const key = pendingKey(record.roomId, record.clientMsgId);
    if (this.pendingInFlight.has(key)) return;
    const before = useChatStore.getState().pending.records[key];
    if (!before || before.status === 'failed' || before.status === 'acked') return;
    this.pendingInFlight.add(key);
    try {
      const ack = await sendMessageRequest(record.roomId, record.clientMsgId, record.contentType, record.content);
      if (this.stopped) return;
      if (ack.room_id !== record.roomId || ack.client_msg_id !== record.clientMsgId ||
          !isSnowflakeId(ack.message_id)) {
        throw localError('invalid_response', '发送确认不符合约定。');
      }
      let updated: PendingRecord | null = null;
      this.updatePending(pending => {
        const next = applyPendingAck(pending, this.generation, record.roomId, record.clientMsgId, {
          messageId: ack.message_id,
          createdAt: ack.created_at,
        });
        updated = next.records[key] ?? null;
        return next;
      });
      if (updated) {
        await this.saveTransition(updated, '已接受消息的本地状态无法保存。');
        await this.cleanupPendingIfGone(record.roomId, record.clientMsgId);
      }
    } catch (error) {
      if (this.stopped) return;
      const apiError = mapError(error);
      // Queue acceptance is not database persistence: retryable/in-flight
      // results stay unknown (same client_msg_id/content), permanent 4xx or
      // conflict rejections stay failed.
      const mark = isRetryableSendFailure(apiError) ? markPendingUnknown : markPendingFailed;
      let updated: PendingRecord | null = null;
      this.updatePending(pending => {
        const next = mark(pending, this.generation, record.roomId, record.clientMsgId, apiError.code, apiError.message);
        updated = next.records[key] ?? null;
        return next;
      });
      if (updated) {
        await this.saveTransition(updated, '待发状态无法保存。');
        await this.cleanupPendingIfGone(record.roomId, record.clientMsgId);
      }
      if (apiError.code === 'muted' || apiError.code === 'mute_all_active' ||
          apiError.code === 'friendship_required' || apiError.code === 'not_room_member' ||
          apiError.code === 'room_not_found') {
        // A rejected new message key means the local permission view is stale:
        // converge through a post-attempt sync round instead of retrying the send.
        const segments: AuthoritativeSegment[] = apiError.code === 'friendship_required'
          ? ['rooms', 'contacts', 'blocks', 'friend_requests']
          : ['rooms'];
        void this.confirmAuthoritative(segments).catch(() => {});
      }
    } finally {
      this.pendingInFlight.delete(key);
    }
  }

  async sendMessage(roomId: string, content: string, contentType: MessageContentType = 'text/plain', onLocalSave?: () => void) {
    const blocked = protocolWriteError();
    if (blocked) throw blocked;
    if (this.stopped) throw localError('cancelled', '会话已结束。');
    if (!isMessageContentType(contentType)) {
      throw localError('invalid_content_type', '不支持的消息类型。', 400);
    }
    if (contentType === 'text/plain') {
      if (content.length === 0 || utf8ByteLength(content) > MAX_MESSAGE_CONTENT_BYTES) {
        throw localError('invalid_request', '消息内容为空或超过 64 KiB。', 400);
      }
    } else {
      if (!isFileMessageContentType(contentType) || !parseFileMessageContent(content).ok) {
        throw localError('invalid_content', '消息内容格式不正确。', 400);
      }
    }
    const clientMsgId = createClientMsgId();
    const createdAt = new Date().toISOString();
    const temp = createPending(
      createPendingSession(this.user.id, this.generation),
      this.generation,
      { roomId, clientMsgId, content, contentType, createdAt },
    );
    const record = temp.records[pendingKey(roomId, clientMsgId)];
    if (!record) throw localError('invalid_request', '无法创建待发记录。');
    try {
      await savePendingRecord(record);
    } catch {
      useChatStore.getState().setStorageError('消息无法保存到本地，未发送。');
      throw localError('storage_failed', '消息无法保存到本地。');
    }
    if (this.stopped) throw localError('cancelled', '会话已结束。');
    this.updatePending(state => createPending(state, this.generation, {
      roomId, clientMsgId, content, contentType, createdAt,
    }));
    onLocalSave?.();
    const current = useChatStore.getState().pending.records[pendingKey(roomId, clientMsgId)];
    if (current?.status === 'sending') await this.sendPending(current);
  }

  async retryPending(roomId: string, clientMsgId: string) {
    const blocked = protocolWriteError();
    if (blocked) throw blocked;
    if (this.stopped) throw localError('cancelled', '会话已结束。');
    const current = useChatStore.getState().pending;
    const next = beginPendingRetry(current, this.generation, roomId, clientMsgId);
    if (next === current) return;
    const record = next.records[pendingKey(roomId, clientMsgId)];
    if (!record) return;
    try {
      await savePendingRecord(record);
    } catch {
      useChatStore.getState().setStorageError('待发状态无法保存，未发送。');
      throw localError('storage_failed', '待发状态无法保存。');
    }
    if (this.stopped) throw localError('cancelled', '会话已结束。');
    this.updatePending(state => beginPendingRetry(state, this.generation, roomId, clientMsgId));
    const latest = useChatStore.getState().pending.records[pendingKey(roomId, clientMsgId)];
    if (latest?.status === 'sending') await this.sendPending(latest);
    else await this.cleanupPendingIfGone(roomId, clientMsgId);
  }

  async checkPending(roomId: string, clientMsgId: string): Promise<string> {
    const key = pendingKey(roomId, clientMsgId);
    const record = useChatStore.getState().pending.records[key];
    if (this.stopped || !record || record.status === 'sending' || record.status === 'failed') return '';
    if (this.pendingChecks.has(key)) return '正在确认发送结果。';
    this.pendingChecks.add(key);
    try {
      const result = await getMessageSendStatus(roomId, clientMsgId);
      if (this.stopped || useChatStore.getState().pending.records[key] !== record) return '';
      if (result.room_id !== roomId || result.client_msg_id !== clientMsgId ||
          (record.ack && result.message_id && result.message_id !== record.ack.messageId)) {
        throw localError('invalid_response', '发送结果不符合约定。');
      }
      if (result.state === 'not_found') return '暂未查到发送结果。';
      if (result.state === 'persisted') {
        const version = this.roomVersion(roomId);
        const page = await getMessagesBySeq(roomId, [result.room_seq]);
        if (this.stopped || this.roomVersion(roomId) !== version || !this.getRooms()[roomId]) return '';
        const message = page.messages.find(item => item.id === result.message_id && item.room_id === roomId &&
          item.room_seq === result.room_seq && item.client_msg_id === clientMsgId && item.sender_id === this.user.id);
        if (!message) return '消息已存储，当前无法在会话中读取。';
        this.queryClient.setQueryData<RoomMessagesData>(chatKeys.messages(roomId), current =>
          applyMessageEntity(current ?? emptyRoomMessages(), message));
        this.reconcileOfficialMessages(roomId, [message]);
        this.maybeCatchUpGap(roomId);
        return '';
      }
      this.updatePending(pending => result.state === 'accepted'
        ? applyPendingAck(pending, this.generation, roomId, clientMsgId, {
          messageId: result.message_id,
          createdAt: record.ack?.createdAt ?? record.createdAt,
        })
        : markPendingFailed(pending, this.generation, roomId, clientMsgId, result.failure_code, '消息未能写入历史。', true));
      const updated = useChatStore.getState().pending.records[key];
      if (updated) {
        await this.saveTransition(updated, '本地发送结果无法保存。');
        await this.cleanupPendingIfGone(roomId, clientMsgId);
      }
      return result.state === 'accepted' ? '已进入队列，正在等待写入。' : '';
    } finally {
      this.pendingChecks.delete(key);
    }
  }

  async removePendingLocal(roomId: string, clientMsgId: string) {
    if (this.stopped) return;
    const current = useChatStore.getState().pending;
    const next = removePending(current, this.generation, roomId, clientMsgId);
    if (next === current) return;
    try {
      await deletePendingRecord(this.user.id, roomId, clientMsgId);
    } catch {
      useChatStore.getState().setStorageError('待发记录无法从本地移除。');
      return;
    }
    if (!this.stopped) this.updatePending(state => removePending(state, this.generation, roomId, clientMsgId));
  }
}

let currentSession: ChatSession | null = null;
let sessionSequence = 0;

function requireSession(): ChatSession {
  if (!currentSession) throw localError('session_unavailable', '会话尚未开始。');
  return currentSession;
}

export const chatSession = {
  async start(user: AuthUser, queryClient: QueryClient) {
    if (currentSession?.matches(user, queryClient)) return currentSession.start();
    currentSession?.stop();
    currentSession = new ChatSession(user, queryClient, ++sessionSequence);
    return currentSession.start();
  },
  stop() {
    currentSession?.stop();
    currentSession = null;
  },
  ready() {
    return Boolean(currentSession);
  },
  declineCall: (callId: string, commandId: string) => requireSession().calls.decline(callId, commandId),
  startRtcCall: (roomId: string, kind: CallView['media_kind'], commandId: string, inviteUserIds?: string[]) =>
    requireSession().calls.start(roomId, kind, commandId, inviteUserIds),
  manageCallParticipants: (callId: string, commandId: string, change: Parameters<CallSession['manageParticipants']>[2]) =>
    requireSession().calls.manageParticipants(callId, commandId, change),
  acceptRtcCall: (callId: string, commandId: string) => requireSession().calls.accept(callId, commandId),
  leaveRtcCall: (commandId: string) => requireSession().calls.leave(commandId),
  setCallMicrophone: (enabled: boolean) => requireSession().calls.microphone(enabled),
  setCallCamera: (enabled: boolean) => requireSession().calls.camera(enabled),
  selectCallDevice: (kind: MediaDeviceKind, deviceId: string) => requireSession().calls.selectDevice(kind, deviceId),
  listCallDisplaySources: () => requireSession().calls.displaySources(),
  shareCallDisplay: (source: string | null) => requireSession().calls.shareDisplay(source),
  playCallAudio: () => requireSession().calls.playAudio(),
  ensureDirectory: () => requireSession().ensureDirectory(),
  ensureCollection: (segment: SyncCollectionSegment) => requireSession().ensureCollection(segment),
  confirmAuthoritative: (segments: AuthoritativeSegment[]) => requireSession().confirmAuthoritative(segments),
  loadMessages: (roomId: string) => requireSession().loadMessages(roomId),
  jumpToMessage: (roomId: string, messageId: string, sequence: number) => requireSession().jumpToMessage(roomId, messageId, sequence),
  loadOlder: (roomId: string) => requireSession().loadOlder(roomId),
  loadMembers: (roomId: string, fresh = false) => requireSession().ensureMember(roomId, fresh),
  loadMoreMembers: (roomId: string) => requireSession().loadMoreMembers(roomId),
  loadRoomInfo: (roomId: string) => requireSession().loadRoomInfo(roomId),
  refreshRoomState: (roomId: string) => requireSession().refreshRoomState(roomId),
  sendMessage: (roomId: string, content: string, contentType?: MessageContentType, onLocalSave?: () => void) =>
    requireSession().sendMessage(roomId, content, contentType, onLocalSave),
  retryPending: (roomId: string, clientMsgId: string) => requireSession().retryPending(roomId, clientMsgId),
  checkPending: (roomId: string, clientMsgId: string) => requireSession().checkPending(roomId, clientMsgId),
  removePending: (roomId: string, clientMsgId: string) => requireSession().removePendingLocal(roomId, clientMsgId),
  markRead: (roomId: string, lastReadSeq: number) => requireSession().markRead(roomId, lastReadSeq),
  setRoomPin: (roomId: string, pinned: boolean) => requireSession().setRoomPin(roomId, pinned),
  recallMessage: (roomId: string, messageId: string) => requireSession().recallMessage(roomId, messageId),
  createRoom: (input: CreateRoomInput) => requireSession().createRoom(input),
  addRoomMember: (roomId: string, userId: string) => requireSession().addRoomMember(roomId, userId),
  removeRoomMember: (roomId: string, userId: string, expectedEpoch: number) =>
    requireSession().removeRoomMember(roomId, userId, expectedEpoch),
  muteRoomMember: (roomId: string, userId: string, expectedEpoch: number, mutedUntil: string | null) =>
    requireSession().muteRoomMember(roomId, userId, expectedEpoch, mutedUntil),
  setRoomMemberRole: (roomId: string, userId: string, role: 'admin' | 'member', expectedEpoch: number) =>
    requireSession().setRoomMemberRole(roomId, userId, role, expectedEpoch),
  updateRoomProfile: (
    roomId: string,
    input: { expectedProfileVersion: number; name?: string; announcement?: string; avatarFileId?: string | null },
  ) => requireSession().updateRoomProfile(roomId, input),
  addStickerFavorite: (fileId: string, sourceMessageId?: string) =>
    requireSession().addStickerFavorite(fileId, sourceMessageId),
  removeStickerFavorite: (fileId: string) =>
    requireSession().removeStickerFavorite(fileId),
  transferRoomOwnership: (roomId: string, targetUserId: string, expectedAclVersion: number) =>
    requireSession().transferRoomOwnership(roomId, targetUserId, expectedAclVersion),
  setRoomMuteAll: (roomId: string, muteAll: boolean, expectedAclVersion: number) =>
    requireSession().setRoomMuteAll(roomId, muteAll, expectedAclVersion),
  disbandRoom: (roomId: string, expectedAclVersion: number) => requireSession().disbandRoom(roomId, expectedAclVersion),
  manualReconnect: () => requireSession().manualReconnect(),
};
