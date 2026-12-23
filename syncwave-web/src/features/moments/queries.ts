import { useInfiniteQuery, useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import {
  addMomentComment,
  clearMomentCover,
  createMoment,
  deleteMoment,
  deleteMomentComment,
  getMoment,
  getMomentsFeed,
  getMomentsPrivacy,
  getUserMoments,
  likeMoment,
  listCommentReplies,
  listMomentComments,
  listMomentLikes,
  setMomentCover,
  setMomentsPrivacy,
  unlikeMoment,
} from '../../shared/api/moments';
import type { CreateMomentInput } from '../../shared/api/moments-types';
import { momentsKeys } from './query-keys';
import { restoreMomentLikeState, snapshotMomentLikeState, updateMomentCaches } from './cache';

const momentQueryOptions = {
  retry: false,
  staleTime: 30_000,
  refetchOnWindowFocus: false,
  refetchOnReconnect: false,
} as const;

export type UserCover = {
  user_id: string;
  cover_file_id: string | null;
};

export function useMomentsFeed(viewerId: string, limit = 20) {
  return useInfiniteQuery({
    queryKey: momentsKeys.feed(viewerId),
    queryFn: ({ pageParam }) => getMomentsFeed({ cursor: pageParam ?? undefined, limit }),
    initialPageParam: null as string | null,
    getNextPageParam: last => (last.has_more && last.next_cursor ? last.next_cursor : undefined),
    enabled: Boolean(viewerId),
    ...momentQueryOptions,
  });
}

export function useUserMoments(userId: string, limit = 20) {
  return useInfiniteQuery({
    queryKey: momentsKeys.userMoments(userId),
    queryFn: ({ pageParam }) => getUserMoments(userId, { cursor: pageParam ?? undefined, limit }),
    initialPageParam: null as string | null,
    getNextPageParam: last => (last.has_more && last.next_cursor ? last.next_cursor : undefined),
    enabled: Boolean(userId),
    ...momentQueryOptions,
  });
}

export function useUserCover(userId: string, enabled = true) {
  return useQuery({
    queryKey: momentsKeys.cover(userId),
    queryFn: async (): Promise<UserCover> => {
      const page = await getUserMoments(userId, { limit: 1 });
      return { user_id: page.user_id, cover_file_id: page.cover_file_id };
    },
    enabled: Boolean(userId) && enabled,
    ...momentQueryOptions,
  });
}

export function useMoment(momentId: string | null, enabled = true) {
  return useQuery({
    queryKey: momentsKeys.moment(momentId ?? 'none'),
    queryFn: () => getMoment(momentId!),
    enabled: Boolean(momentId) && enabled,
    ...momentQueryOptions,
  });
}

export function useMomentComments(momentId: string | null, enabled = true) {
  return useInfiniteQuery({
    queryKey: momentsKeys.comments(momentId ?? 'none'),
    queryFn: ({ pageParam }) => listMomentComments(momentId!, { cursor: pageParam ?? undefined, limit: 20 }),
    initialPageParam: null as string | null,
    getNextPageParam: last => (last.has_more && last.next_cursor ? last.next_cursor : undefined),
    enabled: Boolean(momentId) && enabled,
    ...momentQueryOptions,
    staleTime: 0,
  });
}

export function useCommentReplies(momentId: string, rootCommentId: string, enabled = true) {
  return useInfiniteQuery({
    queryKey: momentsKeys.replies(momentId, rootCommentId),
    queryFn: ({ pageParam }) =>
      listCommentReplies(momentId, rootCommentId, { cursor: pageParam ?? undefined, limit: 50 }),
    initialPageParam: null as string | null,
    getNextPageParam: last => (last.has_more && last.next_cursor ? last.next_cursor : undefined),
    enabled: Boolean(momentId) && Boolean(rootCommentId) && enabled,
    ...momentQueryOptions,
    staleTime: 0,
  });
}

export function useMomentLikes(momentId: string | null, enabled = true) {
  return useInfiniteQuery({
    queryKey: momentsKeys.likes(momentId ?? 'none'),
    queryFn: ({ pageParam }) => listMomentLikes(momentId!, { cursor: pageParam ?? undefined, limit: 50 }),
    initialPageParam: null as string | null,
    getNextPageParam: last => (last.has_more && last.next_cursor ? last.next_cursor : undefined),
    enabled: Boolean(momentId) && enabled,
    ...momentQueryOptions,
    staleTime: 0,
  });
}

export function useMomentsPrivacy(targetUserId: string, enabled = true) {
  return useQuery({
    queryKey: momentsKeys.privacy(targetUserId),
    queryFn: () => getMomentsPrivacy(targetUserId),
    enabled: Boolean(targetUserId) && enabled,
    ...momentQueryOptions,
  });
}

export function useCreateMoment(viewerId: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (input: CreateMomentInput) => createMoment(input),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: momentsKeys.feedAll });
      void queryClient.invalidateQueries({ queryKey: momentsKeys.userMoments(viewerId) });
    },
  });
}

export function useDeleteMoment() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (momentId: string) => deleteMoment(momentId),
    onSuccess: (_data, momentId) => {
      queryClient.removeQueries({ queryKey: momentsKeys.moment(momentId) });
      queryClient.removeQueries({ queryKey: momentsKeys.comments(momentId) });
      queryClient.removeQueries({ queryKey: momentsKeys.repliesPrefix(momentId) });
      queryClient.removeQueries({ queryKey: momentsKeys.likes(momentId) });
      void queryClient.invalidateQueries({ queryKey: momentsKeys.feedAll });
      void queryClient.invalidateQueries({ queryKey: momentsKeys.userMomentsAll });
    },
  });
}

export function useMomentLike() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({ momentId, liked }: { momentId: string; liked: boolean }) =>
      liked ? likeMoment(momentId) : unlikeMoment(momentId),
    onMutate: async ({ momentId, liked }) => {
      await queryClient.cancelQueries({ predicate: query => {
        const key = query.queryKey;
        return key[0] === 'moments' && (key[1] === 'feed' || key[1] === 'user' || key[1] === 'moment');
      } });
      const snapshot = snapshotMomentLikeState(queryClient, momentId);
      updateMomentCaches(queryClient, momentId, moment => ({
        ...moment,
        viewer_liked: liked,
        like_count: Math.max(0, moment.like_count + (liked ? 1 : -1)),
      }));
      return { snapshot };
    },
    onError: (_error, _variables, context) => {
      if (context?.snapshot) restoreMomentLikeState(queryClient, _variables.momentId, context.snapshot);
    },
    onSuccess: (result) => {
      updateMomentCaches(queryClient, result.moment_id, moment => ({
        ...moment,
        viewer_liked: result.liked,
        like_count: result.like_count,
      }));
      void queryClient.invalidateQueries({ queryKey: momentsKeys.likes(result.moment_id) });
    },
  });
}

export function useCreateComment(momentId: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({ content, replyToCommentId }: { content: string; replyToCommentId?: string }) =>
      addMomentComment(momentId, content, replyToCommentId),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: momentsKeys.comments(momentId) });
      void queryClient.invalidateQueries({ queryKey: momentsKeys.repliesPrefix(momentId) });
      void queryClient.invalidateQueries({ queryKey: momentsKeys.momentAll });
      void queryClient.invalidateQueries({ queryKey: momentsKeys.feedAll });
      void queryClient.invalidateQueries({ queryKey: momentsKeys.userMomentsAll });
    },
  });
}

export function useDeleteComment() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({ momentId, commentId }: { momentId: string; commentId: string }) =>
      deleteMomentComment(momentId, commentId),
    onSuccess: (_data, { momentId }) => {
      void queryClient.invalidateQueries({ queryKey: momentsKeys.comments(momentId) });
      void queryClient.invalidateQueries({ queryKey: momentsKeys.repliesPrefix(momentId) });
      void queryClient.invalidateQueries({ queryKey: momentsKeys.momentAll });
      void queryClient.invalidateQueries({ queryKey: momentsKeys.feedAll });
      void queryClient.invalidateQueries({ queryKey: momentsKeys.userMomentsAll });
    },
  });
}

export function useSetPrivacy(targetUserId: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (input: { hide_their_moments: boolean; hide_my_moments: boolean }) =>
      setMomentsPrivacy(targetUserId, input),
    onSuccess: (data) => {
      queryClient.setQueryData(momentsKeys.privacy(targetUserId), data);
      // Privacy is a fail-closed boundary: drop rather than stale-mark every
      // cached Social view, including covers and interaction details. The
      // privacy settings query itself is refreshed from the mutation result.
      queryClient.removeQueries({
        predicate: query =>
          query.queryKey[0] === 'moments' && query.queryKey[1] !== 'privacy',
      });
    },
  });
}

export function useSetCover(userId: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (fileId: string) => setMomentCover(fileId),
    onSuccess: (data) => {
      queryClient.setQueryData<UserCover>(momentsKeys.cover(userId), {
        user_id: userId,
        cover_file_id: data.file_id,
      });
      void queryClient.invalidateQueries({ queryKey: momentsKeys.cover(userId) });
      void queryClient.invalidateQueries({ queryKey: momentsKeys.userMoments(userId) });
      void queryClient.invalidateQueries({ queryKey: momentsKeys.feedAll });
    },
  });
}

export function useClearCover(userId: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: () => clearMomentCover(),
    onSuccess: () => {
      queryClient.setQueryData<UserCover>(momentsKeys.cover(userId), {
        user_id: userId,
        cover_file_id: null,
      });
      void queryClient.invalidateQueries({ queryKey: momentsKeys.cover(userId) });
      void queryClient.invalidateQueries({ queryKey: momentsKeys.userMoments(userId) });
      void queryClient.invalidateQueries({ queryKey: momentsKeys.feedAll });
    },
  });
}
