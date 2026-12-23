import type { Query, QueryClient, QueryKey } from '@tanstack/react-query';
import type { MomentView } from '../../shared/api/moments-types';
import { patchMomentInData } from './model.ts';

const MOMENT_CONTENT_KEYS = new Set(['feed', 'user', 'moment']);
const RELATION_SEGMENTS = new Set(['contacts', 'blocks', 'friend_requests']);
type LikeState = { viewer_liked: boolean; like_count: number };

export function clearMomentsForRelationSegments(
  queryClient: QueryClient,
  segments: readonly string[],
): void {
  if (segments.some(segment => RELATION_SEGMENTS.has(segment))) {
    queryClient.removeQueries({ queryKey: ['moments'] });
  }
}

export function momentContentPredicate(query: Query): boolean {
  return query.queryKey[0] === 'moments' && MOMENT_CONTENT_KEYS.has(String(query.queryKey[1]));
}

export function updateMomentCaches(
  queryClient: QueryClient,
  momentId: string,
  update: (moment: MomentView) => MomentView,
): void {
  queryClient.setQueriesData(
    { predicate: momentContentPredicate },
    data => patchMomentInData(data, momentId, update),
  );
}

function findMomentInData(data: unknown, momentId: string): MomentView | null {
  if (!data || typeof data !== 'object') return null;
  const record = data as Record<string, unknown>;
  if (Array.isArray(record.pages)) {
    for (const page of record.pages) {
      const found = findMomentInData(page, momentId);
      if (found) return found;
    }
    return null;
  }
  if (Array.isArray(record.items)) {
    for (const item of record.items) {
      const found = findMomentInData(item, momentId);
      if (found) return found;
    }
    return null;
  }
  if (record.id === momentId && typeof record.like_count === 'number') {
    return data as MomentView;
  }
  return null;
}

export function snapshotMomentLikeState(
  queryClient: QueryClient,
  momentId: string,
): Array<[QueryKey, LikeState]> {
  const snapshot: Array<[QueryKey, LikeState]> = [];
  for (const [key, data] of queryClient.getQueriesData({ predicate: momentContentPredicate })) {
    const moment = findMomentInData(data, momentId);
    if (moment) {
      snapshot.push([key, { viewer_liked: moment.viewer_liked, like_count: moment.like_count }]);
    }
  }
  return snapshot;
}

export function restoreMomentLikeState(
  queryClient: QueryClient,
  momentId: string,
  snapshot: Array<[QueryKey, LikeState]>,
): void {
  for (const [key, previous] of snapshot) {
    queryClient.setQueryData(key, data => patchMomentInData(data, momentId, moment => ({
      ...moment,
      viewer_liked: previous.viewer_liked,
      like_count: previous.like_count,
    })));
  }
}
