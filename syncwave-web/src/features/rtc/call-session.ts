import type { QueryClient } from '@tanstack/react-query';
import { ChatApiError, callAction, changeCallParticipants, getActiveCalls, getCall, startCall } from '../../shared/api/chat';
import type { CallView } from '../../shared/realtime/protocol';
import { chatKeys } from '../chat/query-keys';
import { applyCallEvent, applyCallSnapshot, confirmCallDeclined, emptyCalls, incomingCalls, type CallState } from './call-state';
import { MediaSession } from './media-session';

const CALL_CALIBRATION_MS = 5_000;
const MAX_SNAPSHOT_PAGES = 3;

export class CallSession {
  private stopped = false;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private inFlight: Promise<void> | undefined;
  private refreshRequested = false;
  private intent: { callId: string; requiredVersion: number; outgoing: boolean } | null = null;
  private starting = false;
  private readonly media = new MediaSession();

  constructor(private readonly userId: string, private readonly queries: QueryClient) {}

  private state() {
    return this.queries.getQueryData<CallState>(chatKeys.activeCalls) ?? emptyCalls();
  }

  stop() {
    this.stopped = true;
    this.media.stop();
    clearTimeout(this.timer);
    this.queries.removeQueries({ queryKey: chatKeys.activeCalls, exact: true });
    this.queries.removeQueries({ queryKey: [...chatKeys.activeCalls, 'participants'] });
  }

  receive(view: CallView) {
    if (this.stopped) return;
    this.queries.setQueryData<CallState>(chatKeys.activeCalls, current => applyCallEvent(current ?? emptyCalls(), view, Date.now()));
    this.followMediaAuthority();
  }

  refresh() {
    if (this.stopped) return;
    if (this.inFlight) {
      this.refreshRequested = true;
      return;
    }
    clearTimeout(this.timer);
    const started = this.state().revision;
    this.inFlight = this.refreshPages(started).catch(() => {
      // Existing invitations expire locally until the next authoritative read.
    }).finally(() => {
      this.inFlight = undefined;
      if (this.stopped) return;
      if (this.refreshRequested) {
        this.refreshRequested = false;
        this.refresh();
      } else {
        this.timer = setTimeout(() => this.refresh(), CALL_CALIBRATION_MS);
      }
    });
  }

  private async refreshPages(started: number) {
    const items: CallView[] = [];
    let cursor: string | undefined;
    for (let page = 0; page < MAX_SNAPSHOT_PAGES; page += 1) {
      const response = await getActiveCalls(cursor);
      if (this.stopped) return;
      items.push(...response.items);
      cursor = response.next_cursor ?? undefined;
      if (!cursor) break;
    }
    this.queries.setQueryData<CallState>(chatKeys.activeCalls, current =>
      applyCallSnapshot(current ?? emptyCalls(), started, items, cursor === undefined, Date.now()));
    this.followMediaAuthority();
  }

  async decline(callId: string, commandId: string) {
    if (this.stopped || !incomingCalls(this.state(), this.userId, Date.now()).some(entry => entry.view.call_id === callId)) {
      throw new ChatApiError({ code: 'rtc_invitation_unavailable', status: 409, message: '来电已结束。' });
    }
    const receipt = await callAction(callId, 'decline', commandId);
    if (this.stopped) return;
    this.queries.setQueryData<CallState>(chatKeys.activeCalls, current =>
      confirmCallDeclined(current ?? emptyCalls(), receipt.call_id, receipt.version, Date.now()));
    this.refresh();
  }

  async start(roomId: string, kind: CallView['media_kind'], commandId: string, inviteUserIds?: string[]) {
    await this.beginMedia(() => startCall(roomId, kind, commandId, inviteUserIds), true, kind);
  }

  async manageParticipants(callId: string, commandId: string, change: Parameters<typeof changeCallParticipants>[2]) {
    if (this.stopped || this.intent?.callId !== callId || !this.state().entries[callId]?.view?.my_seat.on_this_device) {
      throw new ChatApiError({ code: 'rtc_state_conflict', status: 409, message: '通话已结束。' });
    }
    await changeCallParticipants(callId, commandId, change);
    if (this.stopped) return;
    this.refresh();
    void this.queries.invalidateQueries({ queryKey: chatKeys.callParticipants(callId) });
  }

  async accept(callId: string, commandId: string) {
    const invitation = incomingCalls(this.state(), this.userId, Date.now()).find(({ view }) => view.call_id === callId);
    if (!invitation) {
      throw new ChatApiError({ code: 'rtc_invitation_unavailable', status: 409, message: '来电已结束。' });
    }
    await this.beginMedia(() => callAction(callId, 'accept', commandId), false, invitation.view.media_kind);
  }

  private async beginMedia(action: () => Promise<{ call_id: string; version: number }>, outgoing: boolean, kind: CallView['media_kind']) {
    if (this.stopped || this.starting || this.intent) {
      throw new ChatApiError({ code: 'rtc_busy', status: 409, message: '已有通话。' });
    }
    this.starting = true;
    try {
      const receipt = await action();
      if (this.stopped) return;
      this.intent = { callId: receipt.call_id, requiredVersion: receipt.version, outgoing };
      this.media.prepare(receipt.call_id, kind, outgoing ? 'waiting' : 'connecting');
      this.followMediaAuthority();
      void getCall(receipt.call_id).then(view => this.receive(view)).catch(() => this.refresh());
    } finally {
      this.starting = false;
    }
  }

  private followMediaAuthority() {
    if (!this.intent) return;
    const { callId, requiredVersion } = this.intent;
    const entry = this.state().entries[callId];
    if (!entry || entry.version < requiredVersion) return;
    const view = entry.view;
    if (!view || !view.my_seat.on_this_device) {
      this.media.stop();
      this.intent = null;
      return;
    }
    if (view.state === 'joining' || view.state === 'active') {
      void this.media.connect(callId, view.room_generation);
    }
  }

  async leave(commandId: string) {
    if (!this.intent) return;
    const { callId, outgoing } = this.intent;
    const view = this.state().entries[callId]?.view;
    const action = outgoing && (!view || view.state === 'ringing') ? 'cancel' : 'leave';
    this.media.suspend();
    const receipt = await callAction(callId, action, commandId);
    if (this.stopped) return;
    this.queries.setQueryData<CallState>(chatKeys.activeCalls, current =>
      confirmCallDeclined(current ?? emptyCalls(), receipt.call_id, receipt.version, Date.now()));
    this.followMediaAuthority();
    this.refresh();
  }

  microphone(enabled: boolean) { return this.media.microphone(enabled); }
  camera(enabled: boolean) { return this.media.camera(enabled); }
  selectDevice(kind: MediaDeviceKind, deviceId: string) { return this.media.selectDevice(kind, deviceId); }
  displaySources() { return this.media.displaySources(); }
  shareDisplay(source: string | null) { return this.media.shareDisplay(source); }
  playAudio() { return this.media.playAudio(); }
}
