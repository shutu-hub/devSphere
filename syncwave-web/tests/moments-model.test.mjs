import test from 'node:test';
import assert from 'node:assert/strict';
import { QueryClient } from '@tanstack/react-query';
import {
  flattenCommentThreads,
  flattenLikeUsers,
  flattenPageItems,
  momentTimeText,
  patchMomentInData,
  visibilityText,
} from '../src/features/moments/model.ts';
import {
  clearMomentsForRelationSegments,
  momentContentPredicate,
  restoreMomentLikeState,
  snapshotMomentLikeState,
  updateMomentCaches,
} from '../src/features/moments/cache.ts';
import { useMomentsStore } from '../src/features/moments/store.ts';
import { momentsKeys } from '../src/features/moments/query-keys.ts';

const author = '9007199254740993002';
const timestamp = '2026-12-18T08:00:00Z';

function moment(id, overrides = {}) {
  return {
    id, author_id: author, content: '动态', visibility: 'friends', media: [],
    like_count: 0, comment_count: 0, viewer_liked: false,
    likes_preview: [], comments_preview: [], created_at: timestamp, updated_at: timestamp,
    ...overrides,
  };
}

const comment = (id, root = null) => ({
  id, moment_id: '9007199254740993004', author_id: author, content: '评论',
  root_comment_id: root, reply_to_comment_id: null, reply_to_user_id: null, created_at: timestamp,
});

test('pagination flattening keeps stable order and deduplicates by identity', () => {
  const first = moment('9007199254740993011');
  const second = moment('9007199254740993012');
  const pages = [
    { items: [first, second] },
    { items: [second, moment('9007199254740993013')] },
  ];
  assert.deepEqual(flattenPageItems(pages).map(item => item.id), [
    '9007199254740993011', '9007199254740993012', '9007199254740993013',
  ]);
  const root = comment('9007199254740993021');
  const threads = [
    { items: [{ comment: root, reply_count: 0, latest_replies: [] }] },
    { items: [{ comment: root, reply_count: 0, latest_replies: [] }] },
  ];
  assert.equal(flattenCommentThreads(threads).length, 1);
  const likes = [
    { items: [{ user_id: author, created_at: timestamp }] },
    { items: [{ user_id: author, created_at: timestamp }] },
  ];
  assert.equal(flattenLikeUsers(likes).length, 1);
  assert.equal(flattenPageItems(undefined).length, 0);
  assert.equal(flattenCommentThreads(undefined).length, 0);
  assert.equal(flattenLikeUsers(undefined).length, 0);
});

test('moment cache patching updates infinite pages, detail caches, and nothing else', () => {
  const a = moment('9007199254740993031', { like_count: 1 });
  const b = moment('9007199254740993032', { like_count: 5 });
  const feed = { pages: [{ items: [a, b], pageId: 1 }, { items: [moment('9007199254740993033')] }], pageParams: [null] };
  const patchedFeed = patchMomentInData(feed, a.id, item => ({ ...item, like_count: 2 }));
  assert.equal(patchedFeed.pages[0].items[0].like_count, 2);
  assert.equal(patchedFeed.pages[0].items[1].like_count, 5);
  assert.equal(feed.pages[0].items[0].like_count, 1, 'original data is not mutated');
  const patchedDetail = patchMomentInData(a, a.id, item => ({ ...item, viewer_liked: true }));
  assert.equal(patchedDetail.viewer_liked, true);
  const decoy = { items: [{ id: a.id, something: 'not-a-moment' }] };
  assert.equal(patchMomentInData(decoy, a.id, item => ({ ...item, viewer_liked: true })), decoy);
  assert.equal(patchMomentInData(b, a.id, item => ({ ...item, viewer_liked: true })), b);
});

test('optimistic like rollback restores only the affected moment like fields', () => {
  const client = new QueryClient();
  const a = moment('9007199254740993041', { like_count: 1 });
  const b = moment('9007199254740993042', { like_count: 5 });
  const feedKey = momentsKeys.feed('viewer');
  const detailKey = momentsKeys.moment(a.id);
  client.setQueryData(feedKey, {
    pages: [{ items: [a, b], next_cursor: null, has_more: false, viewer_cover_file_id: null }],
    pageParams: [null],
  });
  client.setQueryData(detailKey, a);
  client.setQueryData(momentsKeys.privacy('x'), { target_user_id: 'x', hide_their_moments: false, hide_my_moments: false });
  assert.equal(momentContentPredicate({ queryKey: momentsKeys.privacy('x') }), false);

  const snapshotA = snapshotMomentLikeState(client, a.id);
  assert.equal(snapshotA.length, 2);
  updateMomentCaches(client, a.id, item => ({
    ...item, viewer_liked: true, like_count: item.like_count + 1, content: '已更新',
  }));
  const snapshotB = snapshotMomentLikeState(client, b.id);
  assert.equal(snapshotB.length, 1);
  updateMomentCaches(client, b.id, item => ({ ...item, viewer_liked: true, like_count: item.like_count + 1 }));

  // Roll back A only: B's optimistic state and A's unrelated fields survive.
  restoreMomentLikeState(client, a.id, snapshotA);
  const feedAfter = client.getQueryData(feedKey);
  const aAfter = feedAfter.pages[0].items[0];
  const bAfter = feedAfter.pages[0].items[1];
  assert.equal(aAfter.viewer_liked, false);
  assert.equal(aAfter.like_count, 1);
  assert.equal(aAfter.content, '已更新');
  assert.equal(bAfter.viewer_liked, true);
  assert.equal(bAfter.like_count, 6);
  assert.equal(client.getQueryData(detailKey).like_count, 1);

  // The privacy cache is never part of moment content updates.
  const privacy = client.getQueryData(momentsKeys.privacy('x'));
  assert.equal(privacy.target_user_id, 'x');
});

test('composer draft store only holds local draft state and resets per account', () => {
  const store = useMomentsStore.getState();
  store.stopSession();
  const initialId = useMomentsStore.getState().draft.clientMomentId;
  useMomentsStore.getState().startAccount('user-a');
  assert.equal(useMomentsStore.getState().accountId, 'user-a');
  assert.notEqual(useMomentsStore.getState().draft.clientMomentId, initialId);
  useMomentsStore.getState().setText('草稿');
  useMomentsStore.getState().setVisibility('selected');
  useMomentsStore.getState().setTargetIds(['9007199254740993002']);
  assert.deepEqual(useMomentsStore.getState().draft.targetIds, ['9007199254740993002']);
  useMomentsStore.getState().setVisibility('friends');
  assert.deepEqual(useMomentsStore.getState().draft.targetIds, []);
  const media = (localId, uploadId) => ({
    localId, kind: 'image', uploadId, status: 'ready', localName: 'a.png', localSize: 1,
    sent: 1, total: 1, fileId: '9007199254740993003', error: null, retryable: false,
  });
  useMomentsStore.getState().addMedia(media('local-1', 'upload-1'));
  useMomentsStore.getState().addMedia(media('local-2', 'upload-2'));
  useMomentsStore.getState().moveMedia('local-2', -1);
  assert.deepEqual(useMomentsStore.getState().draft.media.map(item => item.localId), ['local-2', 'local-1']);
  useMomentsStore.getState().moveMedia('local-2', -1);
  assert.deepEqual(useMomentsStore.getState().draft.media.map(item => item.localId), ['local-2', 'local-1']);
  useMomentsStore.getState().resetClientMomentId();
  const resetId = useMomentsStore.getState().draft.clientMomentId;
  assert.notEqual(resetId, initialId);
  useMomentsStore.getState().clearDraft();
  assert.equal(useMomentsStore.getState().draft.text, '');
  assert.equal(useMomentsStore.getState().draft.media.length, 0);
  assert.notEqual(useMomentsStore.getState().draft.clientMomentId, resetId);
  useMomentsStore.getState().startAccount('user-b');
  assert.equal(useMomentsStore.getState().accountId, 'user-b');
  assert.equal(useMomentsStore.getState().draft.text, '');
  useMomentsStore.getState().stopSession();
  assert.equal(useMomentsStore.getState().accountId, null);
});

test('relationship changes clear every Moments cache immediately', () => {
  const client = new QueryClient();
  client.setQueryData(momentsKeys.feed('self'), { pages: [], pageParams: [null] });
  client.setQueryData(momentsKeys.userMoments('friend'), { pages: [], pageParams: [null] });
  client.setQueryData(momentsKeys.cover('friend'), { user_id: 'friend', cover_file_id: 'file-1' });
  clearMomentsForRelationSegments(client, ['rooms']);
  assert.equal(client.getQueryData(momentsKeys.feed('self')) !== undefined, true);
  clearMomentsForRelationSegments(client, ['contacts']);
  assert.equal(client.getQueryData(momentsKeys.feed('self')), undefined);
  assert.equal(client.getQueryData(momentsKeys.userMoments('friend')), undefined);
  assert.equal(client.getQueryData(momentsKeys.cover('friend')), undefined);
});

test('moment display helpers are deterministic and fail closed', () => {
  assert.equal(visibilityText('friends'), '朋友可见');
  assert.equal(visibilityText('private'), '仅自己');
  assert.equal(visibilityText('selected'), '部分可见');
  assert.equal(visibilityText('excluded'), '不给谁看');
  assert.equal(momentTimeText('not-a-date'), '');
  assert.notEqual(momentTimeText(timestamp), '');
  assert.notEqual(momentsKeys.feed('a')[2], momentsKeys.feed('b')[2]);
  assert.notEqual(momentsKeys.cover('a')[2], momentsKeys.cover('b')[2]);
});
