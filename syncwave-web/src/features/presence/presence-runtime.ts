import { useEffect, useMemo, useRef } from 'react';
import { create } from 'zustand';
import {
  desktop,
  type RealtimeConnectResult,
  type RealtimeFrame,
} from '../../shared/api/desktop';
import { isSnowflakeId } from '../../shared/lib/snowflake-id';
import { parseServerFrame, type PresenceStatusData } from '../../shared/realtime/protocol';

export type PresenceEntry =
  | { state: 'loading'; platforms: [] }
  | { state: 'unavailable'; platforms: [] }
  | { state: 'ready'; platforms: string[] };

type PresenceStore = {
  entries: Record<string, PresenceEntry>;
};

export const usePresenceStore = create<PresenceStore>(() => ({ entries: {} }));

const LOADING_ENTRY: PresenceEntry = { state: 'loading', platforms: [] };
const UNAVAILABLE_ENTRY: PresenceEntry = { state: 'unavailable', platforms: [] };
const OFFLINE_ENTRY: PresenceEntry = { state: 'ready', platforms: [] };
const EMPTY_IDS: string[] = [];

type PendingPresenceRequest = {
  id: string;
  connectionId: string;
  subscribe: string[];
  unsubscribe: string[];
};

function samePlatforms(left: string[], right: string[]): boolean {
  return left.length === right.length && left.every((platform, index) => platform === right[index]);
}

function readyEntry(platforms: string[]): PresenceEntry {
  return platforms.length === 0 ? OFFLINE_ENTRY : { state: 'ready', platforms };
}

function requestId(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(16));
  return `presence-${Array.from(bytes, byte => byte.toString(16).padStart(2, '0')).join('')}`;
}

class PresenceRuntime {
  private started = false;
  private targets = new Map<symbol, Set<string>>();
  private desired = new Set<string>();
  private subscribed = new Set<string>();
  private blockedSubscribe = new Set<string>();
  private blockedUnsubscribe = new Set<string>();
  private connectionId: string | null = null;
  private open = false;
  private inFlight: PendingPresenceRequest | null = null;
  private sending = false;

  start() {
    if (this.started) return;
    try {
      const realtime = desktop().chat.realtime;
      realtime.onState(event => this.handleState(event));
      realtime.onFrame(event => this.handleFrame(event));
      this.started = true;
    } catch {
      this.started = false;
    }
  }

  reset() {
    this.targets.clear();
    this.desired.clear();
    this.subscribed.clear();
    this.blockedSubscribe.clear();
    this.blockedUnsubscribe.clear();
    this.connectionId = null;
    this.open = false;
    this.inFlight = null;
    usePresenceStore.setState({ entries: {} });
  }

  setTargets(token: symbol, userIds: readonly string[]) {
    this.start();
    this.targets.set(token, new Set(userIds.filter(isSnowflakeId)));
    this.refreshDesired();
  }

  removeTargets(token: symbol) {
    if (!this.targets.delete(token)) return;
    this.refreshDesired();
  }

  connected(connectionId: string) {
    this.start();
    if (typeof connectionId !== 'string' || connectionId.length === 0) return;
    if (connectionId !== this.connectionId) {
      this.connectionId = connectionId;
      this.open = false;
      this.subscribed.clear();
      this.blockedSubscribe.clear();
      this.blockedUnsubscribe.clear();
      this.inFlight = null;
    }
    if (this.open) return;
    this.open = true;
    this.subscribed.clear();
    this.blockedSubscribe.clear();
    this.blockedUnsubscribe.clear();
    this.inFlight = null;
    this.updateEntries(entries => {
      for (const id of this.desired) entries[id] = LOADING_ENTRY;
    });
    this.sendNext();
  }

  private updateEntries(update: (entries: Record<string, PresenceEntry>) => void) {
    const entries = { ...usePresenceStore.getState().entries };
    update(entries);
    usePresenceStore.setState({ entries });
  }

  private refreshDesired() {
    const old = this.desired;
    const next = new Set<string>();
    for (const ids of this.targets.values()) {
      for (const id of ids) next.add(id);
    }
    if (next.size === old.size && [...next].every(id => old.has(id))) {
      this.sendNext();
      return;
    }
    const added = [...next].filter(id => !old.has(id));
    const removed = [...old].filter(id => !next.has(id));
    this.desired = next;
    this.updateEntries(entries => {
      for (const id of removed) {
        delete entries[id];
        this.blockedSubscribe.delete(id);
      }
      for (const id of added) {
        this.blockedUnsubscribe.delete(id);
        if (!entries[id]) {
          entries[id] = this.open && !this.blockedSubscribe.has(id) ? LOADING_ENTRY : UNAVAILABLE_ENTRY;
        }
      }
    });
    this.sendNext();
  }

  private handleState(event: RealtimeConnectResult) {
    if (!event || typeof event.connectionId !== 'string') return;
    const changed = event.connectionId !== this.connectionId;
    if (changed) {
      this.connectionId = event.connectionId;
      this.open = false;
      this.subscribed.clear();
      this.blockedSubscribe.clear();
      this.blockedUnsubscribe.clear();
      this.inFlight = null;
    }
    if (event.state === 'open') {
      this.connected(event.connectionId);
      return;
    }
    this.open = false;
    this.subscribed.clear();
    this.inFlight = null;
    this.updateEntries(entries => {
      for (const id of this.desired) {
        if (entries[id]) entries[id] = UNAVAILABLE_ENTRY;
      }
    });
  }

  private handleFrame(event: RealtimeFrame) {
    if (!event || event.connectionId !== this.connectionId || typeof event.frame !== 'string') return;
    // Presence frames and request errors are rare; skip parsing the bulk of
    // message/read traffic twice in the renderer.
    if (!event.frame.includes('"presence.') && !event.frame.includes('"type":"error"')) return;
    const frame = parseServerFrame(event.frame);
    if (!frame) return;
    if (frame.type === 'presence.snapshot') {
      this.handleSnapshot(frame.request_id, frame.subscriptions);
    } else if (frame.type === 'presence.updated') {
      this.handleUpdated(frame.data);
    } else if (frame.type === 'error') {
      this.handleError(frame.request_id);
    }
  }

  private handleSnapshot(requestId: string, subscriptions: PresenceStatusData[]) {
    const request = this.inFlight;
    if (!request || request.id !== requestId || request.connectionId !== this.connectionId) return;
    this.inFlight = null;
    this.subscribed = new Set(subscriptions.map(status => status.user_id));
    const byUser = new Map(subscriptions.map(status => [status.user_id, status.online_platforms]));
    this.updateEntries(entries => {
      for (const id of Object.keys(entries)) {
        if (!this.desired.has(id)) delete entries[id];
      }
      for (const id of this.desired) {
        const platforms = byUser.get(id);
        if (platforms) {
          const current = entries[id];
          if (!(current?.state === 'ready' && samePlatforms(current.platforms, platforms))) {
            entries[id] = readyEntry(platforms);
          }
        } else if (this.blockedSubscribe.has(id)) {
          entries[id] = UNAVAILABLE_ENTRY;
        } else {
          entries[id] = LOADING_ENTRY;
        }
      }
    });
    this.sendNext();
  }

  private handleUpdated(status: PresenceStatusData) {
    if (!this.desired.has(status.user_id)) return;
    this.updateEntries(entries => {
      const current = entries[status.user_id];
      if (current?.state === 'ready' && samePlatforms(current.platforms, status.online_platforms)) return;
      entries[status.user_id] = readyEntry(status.online_platforms);
    });
  }

  private handleError(requestId: string | undefined) {
    const request = this.inFlight;
    if (!request || requestId !== request.id) return;
    this.failRequest(request);
    this.sendNext();
  }

  private failRequest(request: PendingPresenceRequest) {
    if (this.inFlight?.id !== request.id) return;
    this.inFlight = null;
    for (const id of request.subscribe) this.blockedSubscribe.add(id);
    for (const id of request.unsubscribe) this.blockedUnsubscribe.add(id);
    this.updateEntries(entries => {
      for (const id of request.subscribe) {
        if (this.desired.has(id)) entries[id] = UNAVAILABLE_ENTRY;
      }
    });
  }

  private sendNext() {
    if (!this.open || !this.connectionId || this.inFlight || this.sending) return;
    const subscribe = [...this.desired].filter(id => !this.subscribed.has(id) && !this.blockedSubscribe.has(id));
    const unsubscribe = [...this.subscribed].filter(id => !this.desired.has(id) && !this.blockedUnsubscribe.has(id));
    if (subscribe.length === 0 && unsubscribe.length === 0) return;
    const request: PendingPresenceRequest = {
      id: requestId(),
      connectionId: this.connectionId,
      subscribe,
      unsubscribe,
    };
    this.sending = true;
    this.inFlight = request;
    void this.dispatch(request);
  }

  private async dispatch(request: PendingPresenceRequest) {
    try {
      const result = await desktop().chat.realtime.presenceSubscriptions({
        request_id: request.id,
        subscribe_user_ids: request.subscribe,
        unsubscribe_user_ids: request.unsubscribe,
      });
      if (!result?.ok) this.failRequest(request);
    } catch {
      this.failRequest(request);
    } finally {
      this.sending = false;
      if (!this.inFlight) this.sendNext();
    }
  }
}

export const presenceRuntime = new PresenceRuntime();

export function usePresenceTargets(userIds: readonly string[]) {
  const token = useRef<symbol | null>(null);
  if (token.current === null) token.current = Symbol('presence');
  const key = useMemo(() => [...new Set(userIds.filter(isSnowflakeId))].sort().join(','), [userIds]);
  const targets = useMemo(() => (key.length === 0 ? EMPTY_IDS : key.split(',')), [key]);
  useEffect(() => {
    const target = token.current!;
    presenceRuntime.start();
    presenceRuntime.setTargets(target, targets);
    return () => presenceRuntime.removeTargets(target);
  }, [targets]);
}

export function usePresenceStatus(userId: string): PresenceEntry | undefined {
  return usePresenceStore(state => state.entries[userId]);
}
