import test from 'node:test';
import assert from 'node:assert/strict';
import {
  isCommentPage,
  isCommentThreadPage,
  isCommentView,
  isCoverView,
  isMomentGrantResponse,
  isMomentLikeView,
  isMomentLikesPage,
  isMomentView,
  isMomentsCursor,
  isMomentsFeedPage,
  isPrivacyView,
  isUserMomentsPage,
  momentsErrorMessage,
  validateCommentsInput,
  validateCreateMomentInput,
  validateMomentLimit,
} from '../src/shared/api/moments-validation.ts';

const user = '9007199254740993001';
const author = '9007199254740993002';
const file = '9007199254740993003';
const moment = '9007199254740993004';
const commentId = '9007199254740993005';
const timestamp = '2026-12-18T08:00:00Z';
const cursor = 'm1.cGF5bG9hZA.c2lnbmF0dXJl';

const comment = {
  id: commentId, moment_id: moment, author_id: user, content: '风景不错',
  root_comment_id: null, reply_to_comment_id: null, reply_to_user_id: null, created_at: timestamp,
};
const momentView = {
  id: moment, author_id: author, content: '周末爬山', visibility: 'friends',
  media: [{ file_id: file, kind: 'image', position: 0 }],
  like_count: 1, comment_count: 1, viewer_liked: false,
  likes_preview: [{ user_id: user, created_at: timestamp }],
  comments_preview: [comment],
  created_at: timestamp, updated_at: timestamp,
};

test('moments validation accepts exact contract views and rejects malformed fields', () => {
  assert.equal(isMomentView(momentView), true);
  assert.equal(isCommentView(comment), true);
  assert.equal(isMomentsFeedPage({
    viewer_cover_file_id: file, items: [momentView], next_cursor: cursor, has_more: true,
  }), true);
  assert.equal(isUserMomentsPage({
    user_id: user, cover_file_id: null, items: [], next_cursor: null, has_more: false,
  }), true);
  assert.equal(isMomentLikeView({ moment_id: moment, liked: true, like_count: 2 }), true);
  assert.equal(isMomentLikesPage({
    items: [{ user_id: user, created_at: timestamp }], next_cursor: null, has_more: false,
  }), true);
  assert.equal(isCommentThreadPage({
    items: [{ comment, reply_count: 1, latest_replies: [comment] }],
    next_cursor: null, has_more: false,
  }), true);
  assert.equal(isCommentPage({ items: [comment], next_cursor: cursor, has_more: true }), true);
  assert.equal(isPrivacyView({ target_user_id: user, hide_their_moments: true, hide_my_moments: false }), true);
  assert.equal(isCoverView({ file_id: file }), true);
  assert.equal(isMomentGrantResponse({
    grants: [{ file_id: file, grant: `v1.${'a'.repeat(32)}`, expires_at: timestamp }],
  }), true);

  for (const bad of [
    { ...momentView, id: '01' },
    { ...momentView, id: '01a27d62-7daf-7c73-ab5f-6c8e4709ac11' },
    { ...momentView, author_id: 123 },
    { ...momentView, visibility: 'public' },
    { ...momentView, content: 'a'.repeat(2001) },
    { ...momentView, media: [{ file_id: file, kind: 'image', position: 9 }] },
    { ...momentView, media: [{ file_id: file, kind: 'gif', position: 0 }] },
    { ...momentView, like_count: -1 },
    { ...momentView, comment_count: 1.5 },
    { ...momentView, viewer_liked: 'false' },
    { ...momentView, likes_preview: Array.from({ length: 11 }, () => ({ user_id: user, created_at: timestamp })) },
    { ...momentView, comments_preview: Array.from({ length: 6 }, () => comment) },
    { ...momentView, created_at: 'yesterday' },
    { ...momentView, extra: true },
  ]) assert.equal(isMomentView(bad), false);
  for (const bad of [
    { ...comment, content: '' }, { ...comment, root_comment_id: 'x' }, { ...comment, extra: 1 },
  ]) assert.equal(isCommentView(bad), false);
  assert.equal(isMomentsFeedPage({
    viewer_cover_file_id: file, items: [], next_cursor: null, has_more: true,
  }), false);
  assert.equal(isMomentsFeedPage({
    viewer_cover_file_id: file, items: [], next_cursor: 'v1.token', has_more: true,
  }), false);
  assert.equal(isUserMomentsPage({
    user_id: user, cover_file_id: null, items: [], next_cursor: 'x', has_more: false,
  }), false);
  assert.equal(isCommentThreadPage({
    items: [{ comment, reply_count: 1, latest_replies: [comment, comment, comment] }],
    next_cursor: null, has_more: false,
  }), false);
  assert.equal(isPrivacyView({ target_user_id: user, hide_their_moments: true }), false);
  assert.equal(isMomentGrantResponse({
    grants: [{
      file_id: file, grant: `v1.${'a'.repeat(32)}`, expires_at: timestamp,
    }, {
      file_id: file, grant: `v1.${'b'.repeat(32)}`, expires_at: timestamp,
    }],
  }), false);
});

test('moment create validation enforces content, media, visibility and audience rules', () => {
  const valid = {
    client_moment_id: 'moment-1', content: '周末爬山',
    media: [{ file_id: file, kind: 'image' }], visibility: 'friends',
  };
  assert.deepEqual(validateCreateMomentInput(valid), { ok: true });
  assert.deepEqual(validateCreateMomentInput({
    ...valid, content: '', visibility: 'selected', target_user_ids: [user],
  }), { ok: true });
  assert.deepEqual(validateCreateMomentInput({
    ...valid, content: '字'.repeat(2000), media: [],
  }), { ok: true });
  for (const bad of [
    null, { ...valid, extra: 1 }, { ...valid, client_moment_id: 'bad id' },
    { ...valid, content: '字'.repeat(2001) },
    { ...valid, content: 1 },
    { ...valid, media: [{ file_id: file, kind: 'image' }, { file_id: file, kind: 'image' }] },
    { ...valid, media: [{ file_id: 'x', kind: 'image' }] },
    { ...valid, media: [{ file_id: file, kind: 'gif' }] },
    { ...valid, media: [{ file_id: file, kind: 'image', extra: 1 }] },
    { ...valid, media: [{ file_id: file, kind: 'video' }, { file_id: author, kind: 'image' }] },
    { ...valid, media: [{ file_id: file, kind: 'video' }, { file_id: author, kind: 'video' }] },
    { ...valid, media: Array.from({ length: 10 }, (_, index) => ({
      file_id: String(9007199254740993000n + BigInt(index)), kind: 'image',
    })) },
    { ...valid, visibility: 'public' },
    { ...valid, visibility: 'selected' },
    { ...valid, visibility: 'selected', target_user_ids: [] },
    { ...valid, visibility: 'selected', target_user_ids: [user, user] },
    { ...valid, visibility: 'selected', target_user_ids: ['x'] },
    { ...valid, visibility: 'friends', target_user_ids: [user] },
    { ...valid, content: '', media: [] },
  ]) assert.equal(validateCreateMomentInput(bad).ok, false);
});

test('comment validation, cursors, limits and stable errors are bounded', () => {
  assert.deepEqual(validateCommentsInput({ content: '你好' }), { ok: true, content: '你好' });
  assert.deepEqual(validateCommentsInput({ content: '你好', reply_to_comment_id: commentId }), {
    ok: true, content: '你好', replyTo: commentId,
  });
  for (const bad of [
    { content: '' }, { content: 'a'.repeat(501) }, { content: 'x', reply_to_comment_id: '01' },
    { content: 'x', extra: 1 }, null,
  ]) assert.equal(validateCommentsInput(bad).ok, false);
  assert.equal(isMomentsCursor(cursor), true);
  for (const bad of [null, '', 'v1.token', 'm1.a', 'm1.a.b.c', `m1.${'a'.repeat(2000)}.${'b'.repeat(3000)}`, 'm1.a b.c']) {
    assert.equal(isMomentsCursor(bad), false, String(bad));
  }
  assert.equal(validateMomentLimit(1, 1, 50), true);
  assert.equal(validateMomentLimit(50, 1, 50), true);
  assert.equal(validateMomentLimit(51, 1, 50), false);
  assert.equal(validateMomentLimit(0, 1, 50), false);
  assert.equal(validateMomentLimit(1.5, 1, 50), false);
  assert.equal(momentsErrorMessage('moment_not_found'), '动态不存在或已不可见。');
  assert.equal(momentsErrorMessage('invalid_cursor'), '内容已变化，请刷新后重试。');
  assert.equal(momentsErrorMessage('unknown_code', '服务消息'), '服务消息');
});
