import { useQueries, useQuery, useQueryClient } from '@tanstack/react-query';
import { ChatApiError, getUser } from '../../shared/api/chat';
import type {
  ContactView, StickerFavoriteView, SyncFriendRequestView, UserBlockView,
} from '../../shared/api/chat-types';
import { chatSession } from './session-runtime';
import { chatKeys } from './query-keys';
import type { SyncCollectionSegment } from './model/sync';

const chatQueryOptions = {
  retry: false,
  staleTime: Infinity,
  refetchOnWindowFocus: false,
  refetchOnReconnect: false,
} as const;

export function useRooms() {
  return useQuery({
    queryKey: chatKeys.rooms,
    queryFn: () => chatSession.ensureDirectory(),
    ...chatQueryOptions,
  });
}

export function useMessages(roomId: string | null) {
  return useQuery({
    queryKey: chatKeys.messages(roomId ?? 'none'),
    queryFn: () => chatSession.loadMessages(roomId!),
    enabled: Boolean(roomId),
    ...chatQueryOptions,
  });
}

export function useMembers(roomId: string | null, enabled = true) {
  return useQuery({
    queryKey: chatKeys.members(roomId ?? 'none'),
    queryFn: () => chatSession.loadMembers(roomId!, true),
    enabled: Boolean(roomId) && enabled,
    ...chatQueryOptions,
    staleTime: 0,
  });
}

export function useRoomInfo(roomId: string | null, enabled = true) {
  return useQuery({
    queryKey: chatKeys.roomInfo(roomId ?? 'none'),
    queryFn: () => chatSession.loadRoomInfo(roomId!),
    enabled: Boolean(roomId) && enabled,
    ...chatQueryOptions,
    staleTime: 0,
  });
}

export function useProfile(userId: string) {
  return useQuery({
    queryKey: chatKeys.profile(userId),
    queryFn: () => getUser(userId),
    enabled: Boolean(userId),
    ...chatQueryOptions,
  });
}

export function useProfiles(userIds: string[]) {
  return useQueries({
    queries: userIds.map(userId => ({
      queryKey: chatKeys.profile(userId),
      queryFn: () => getUser(userId),
      enabled: Boolean(userId),
      ...chatQueryOptions,
    })),
  });
}

function useCollection<T>(
  key: readonly unknown[],
  segment: SyncCollectionSegment,
  enabled: boolean,
  incompleteMessage = '联系人数据尚未完成同步。',
) {
  const queryClient = useQueryClient();
  return useQuery({
    queryKey: key,
    queryFn: async () => {
      await chatSession.ensureCollection(segment);
      const data = queryClient.getQueryData<T>(key);
      if (data === undefined) {
        throw new ChatApiError({ code: 'invalid_response', message: incompleteMessage, status: 0 });
      }
      return data;
    },
    enabled,
    ...chatQueryOptions,
  });
}

export function useContacts(enabled = true) {
  return useCollection<ContactView[]>(chatKeys.contacts, 'contacts', enabled);
}

export function useFriendRequests(enabled = true) {
  return useCollection<SyncFriendRequestView[]>(chatKeys.friendRequests, 'friend_requests', enabled);
}

export function useBlocks(enabled = true) {
  return useCollection<UserBlockView[]>(chatKeys.blocks, 'blocks', enabled);
}

export function useStickerFavorites(enabled = true) {
  return useCollection<StickerFavoriteView[]>(
    chatKeys.stickerFavorites,
    'sticker_favorites',
    enabled,
    '我的表情尚未完成同步。',
  );
}
