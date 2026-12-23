import type {
  ContactView,
  SyncFriendRequestView,
  UserBlockView,
  UserProfile,
} from '../../shared/api/chat-types';
import { compareSnowflakeIds } from '../../shared/lib/snowflake-id.ts';

export type RelationKind = 'blocked' | 'friend' | 'incoming' | 'outgoing' | 'none';

export type RelationInfo = {
  kind: RelationKind;
  remark: string | null;
  requestId: string | null;
};

export type ProfileState = 'loading' | 'error' | 'ready';

export function sortByCreatedDesc<T>(
  items: T[],
  created: (item: T) => string,
  id: (item: T) => string,
): T[] {
  return [...items].sort((left, right) => {
    const leftTime = Date.parse(created(left));
    const rightTime = Date.parse(created(right));
    if (Number.isFinite(leftTime) && Number.isFinite(rightTime) && leftTime !== rightTime) {
      return rightTime - leftTime;
    }
    return compareSnowflakeIds(id(right), id(left));
  });
}

export function sortedContacts(contacts: ContactView[]): ContactView[] {
  return sortByCreatedDesc(contacts, item => item.created_at, item => item.user_id);
}

export function sortedRequests(requests: SyncFriendRequestView[]): SyncFriendRequestView[] {
  return sortByCreatedDesc(requests, item => item.created_at, item => item.id);
}

export function sortedBlocks(blocks: UserBlockView[]): UserBlockView[] {
  return sortByCreatedDesc(blocks, item => item.created_at, item => item.user_id);
}

export function remarkFor(contacts: ContactView[] | undefined, userId: string): string | null {
  return contacts?.find(item => item.user_id === userId)?.remark ?? null;
}

export function contactName(
  profile: UserProfile | null | undefined,
  remark: string | null,
  state: ProfileState,
): string {
  if (remark) return remark;
  if (profile) return profile.display_name || profile.username;
  return state === 'error' ? '资料暂不可用' : '加载中…';
}

export function relationInfo(
  selfId: string,
  userId: string,
  contacts: ContactView[] | undefined,
  requests: SyncFriendRequestView[] | undefined,
  blocks: UserBlockView[] | undefined,
): RelationInfo | null {
  if (!contacts || !requests || !blocks) return null;
  const remark = contacts.find(item => item.user_id === userId)?.remark ?? null;
  if (blocks.some(item => item.user_id === userId)) {
    return { kind: 'blocked', remark, requestId: null };
  }
  if (contacts.some(item => item.user_id === userId)) {
    return { kind: 'friend', remark, requestId: null };
  }
  const incoming = requests.find(item => item.status === 'pending' &&
    item.requester_id === userId && item.target_id === selfId);
  if (incoming) return { kind: 'incoming', remark: null, requestId: incoming.id };
  const outgoing = requests.find(item => item.status === 'pending' &&
    item.requester_id === selfId && item.target_id === userId);
  if (outgoing) return { kind: 'outgoing', remark: null, requestId: outgoing.id };
  return { kind: 'none', remark: null, requestId: null };
}

export function incomingRequestCount(requests: SyncFriendRequestView[] | undefined, selfId: string): number {
  if (!requests) return 0;
  return requests.filter(item => item.status === 'pending' && item.target_id === selfId).length;
}
