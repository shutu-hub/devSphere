import test from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { validateChatRequest } from '../electron/chat-policy.mjs';
import { endpointsFromEnv, isServiceId, parseHealth } from '../electron/health-policy.mjs';
import {
  MAX_UPLOAD_BYTES,
  PURPOSE_BY_TARGET,
  isSafeVideoResponseMime,
  isUploadViewSafeForTarget,
  validateFileContext,
  validatePickUploadInput,
  validateReadVideoInput,
} from '../electron/files-policy.mjs';

const user = '9007199254740993001';
const other = '9007199254740993002';
const file = '9007199254740993003';
const moment = '9007199254740993004';
const comment = '9007199254740993005';
const cursor = 'm1.cGF5bG9hZA.c2lnbmF0dXJl';
const uploadId = 'a'.repeat(32);
const operationId = 'b'.repeat(32);

const validMoment = {
  client_moment_id: 'moment-1',
  content: '周末爬山',
  media: [{ file_id: file, kind: 'image' }],
  visibility: 'friends',
};

test('Social endpoint is process-owned loopback and health requires Postgres only', () => {
  assert.equal(isServiceId('social'), true);
  assert.equal(endpointsFromEnv({}).social, 'http://127.0.0.1:17006');
  assert.equal(endpointsFromEnv({ SYNCWAVE_SOCIAL_ENDPOINT: 'http://127.0.0.1:18006' }).social, 'http://127.0.0.1:18006');
  for (const value of [
    'http://example.test:17006', 'http://localhost:17006', 'https://127.0.0.1:17006',
    'http://u:p@127.0.0.1:17006', 'http://127.0.0.1:17006/path', 'http://127.0.0.1:80',
  ]) {
    assert.throws(() => endpointsFromEnv({ SYNCWAVE_SOCIAL_ENDPOINT: value }));
  }
  assert.equal(parseHealth(200, JSON.stringify({
    service: 'social', status: 'ok', checks: { postgres: { status: 'ok', required: true } },
  }), 'social').status, 'ok');
  assert.equal(parseHealth(200, JSON.stringify({
    service: 'social', status: 'degraded',
    checks: { postgres: { status: 'ok', required: true }, nats: { status: 'ok', required: false } },
  }), 'social').reason, 'invalid_response');
  assert.equal(parseHealth(503, JSON.stringify({
    service: 'social', status: 'unavailable', checks: { postgres: { status: 'unavailable', required: true } },
  }), 'social').status, 'unavailable');
});

test('Social routes accept only the frozen external contract', () => {
  const cases = [
    [{ method: 'POST', path: '/v1/moments', body: validMoment }, 'social'],
    [{ method: 'POST', path: '/v1/moments', body: { ...validMoment, content: '', media: [] } }],
  ];
  assert.throws(() => validateChatRequest(cases[1][0]), { code: 'invalid_request' });
  const accepted = [
    validMoment,
    {
      client_moment_id: 'moment-2', content: '', media: [{ file_id: file, kind: 'video' }],
      visibility: 'private',
    },
    {
      client_moment_id: 'moment-3', content: '相册', media: [], visibility: 'selected',
      target_user_ids: [other],
    },
    {
      client_moment_id: 'moment-4', content: '相册', media: [], visibility: 'excluded',
      target_user_ids: [other],
    },
  ];
  for (const body of accepted) {
    assert.equal(validateChatRequest({ method: 'POST', path: '/v1/moments', body }).service, 'social');
  }
  const inputs = [
    { method: 'GET', path: '/v1/moments/feed', query: { limit: '20' } },
    { method: 'GET', path: '/v1/moments/feed', query: { limit: '50', cursor } },
    { method: 'GET', path: `/v1/moments/users/${user}`, query: { limit: '20', cursor } },
    { method: 'GET', path: `/v1/moments/${moment}` },
    { method: 'DELETE', path: `/v1/moments/${moment}` },
    { method: 'PUT', path: `/v1/moments/${moment}/like` },
    { method: 'DELETE', path: `/v1/moments/${moment}/like` },
    { method: 'GET', path: `/v1/moments/${moment}/likes`, query: { limit: '100', cursor } },
    { method: 'POST', path: `/v1/moments/${moment}/comments`, body: { content: '风景不错' } },
    {
      method: 'POST', path: `/v1/moments/${moment}/comments`,
      body: { content: '回复你', reply_to_comment_id: comment },
    },
    { method: 'GET', path: `/v1/moments/${moment}/comments`, query: { limit: '20', cursor } },
    {
      method: 'GET',
      path: `/v1/moments/${moment}/comments/${comment}/replies`,
      query: { limit: '50', cursor },
    },
    { method: 'DELETE', path: `/v1/moments/${moment}/comments/${comment}` },
    { method: 'GET', path: `/v1/moments/privacy/${user}` },
    {
      method: 'PUT', path: `/v1/moments/privacy/${user}`,
      body: { hide_their_moments: true, hide_my_moments: false },
    },
    { method: 'PUT', path: '/v1/moments/cover', body: { file_id: file } },
    { method: 'DELETE', path: '/v1/moments/cover' },
  ];
  for (const input of inputs) assert.equal(validateChatRequest(input).service, 'social', `${input.method} ${input.path}`);
});

test('Social routes reject internal, file-grant, injected and malformed requests', () => {
  const rejected = [
    { method: 'POST', path: '/v1/moments/file-grants', body: { items: [] } },
    { method: 'GET', path: '/v1/moments/file-grants' },
    { method: 'GET', path: '/internal/v1/file-references/verify' },
    { method: 'GET', path: `/v1/moments/${moment}/../profile` },
    { method: 'GET', path: `/v1/moments/${moment}%2flike` },
    { method: 'GET', path: '/v1/moments//feed' },
    { method: 'GET', path: 'http://example.test/v1/moments/feed' },
    { method: 'GET', path: '/v1/moments/feed', query: { limit: '51' } },
    { method: 'GET', path: `/v1/moments/${moment}/likes`, query: { limit: '101' } },
    { method: 'GET', path: '/v1/moments/feed', query: { cursor: 'x' } },
    { method: 'GET', path: '/v1/moments/feed', query: { cursor: 'm1.a' } },
    { method: 'GET', path: '/v1/moments/feed', query: { cursor: 'm1.a.b', limit: '0' } },
    { method: 'GET', path: '/v1/moments/feed', query: { extra: '1' } },
    { method: 'POST', path: '/v1/moments/feed' },
    { method: 'GET', path: `/v1/moments/${moment}/like` },
    { method: 'PATCH', path: `/v1/moments/${moment}/like` },
    { method: 'GET', path: `/v1/moments/not-an-id` },
    { method: 'GET', path: `/v1/moments/users/01` },
    { method: 'GET', path: `/v1/moments/${moment}/comments/${comment}/likes` },
  ];
  for (const input of rejected) {
    assert.throws(() => validateChatRequest(input), { code: 'invalid_request' }, `${input.method} ${input.path}`);
  }
  for (const body of [
    null, [], { ...validMoment, extra: 1 }, { ...validMoment, client_moment_id: 'bad id' },
    { ...validMoment, content: 'a'.repeat(2001) },
    { ...validMoment, media: Array.from({ length: 10 }, (_, index) => ({
      file_id: String(9007199254740993000n + BigInt(index + 10)), kind: 'image',
    })) },
    { ...validMoment, media: [{ file_id: file, kind: 'image' }, { file_id: other, kind: 'video' }] },
    { ...validMoment, media: [{ file_id: file, kind: 'video' }, { file_id: other, kind: 'video' }] },
    { ...validMoment, media: [{ file_id: file, kind: 'gif' }] },
    { ...validMoment, media: [{ file_id: file, kind: 'image' }, { file_id: file, kind: 'image' }] },
    { ...validMoment, media: [{ file_id: file, kind: 'image', extra: 1 }] },
    { ...validMoment, visibility: 'public' },
    { ...validMoment, visibility: 'selected' },
    { ...validMoment, visibility: 'selected', target_user_ids: [] },
    { ...validMoment, visibility: 'selected', target_user_ids: [other, other] },
    { ...validMoment, visibility: 'selected', target_user_ids: ['x'] },
    { ...validMoment, visibility: 'friends', target_user_ids: [other] },
    { ...validMoment, content: '', media: [] },
  ]) {
    assert.throws(() => validateChatRequest({ method: 'POST', path: '/v1/moments', body }), { code: 'invalid_request' });
  }
  for (const body of [
    { content: '' }, { content: 'a'.repeat(501) }, { content: 'hi', reply_to_comment_id: '01' },
    { content: 'hi', extra: 1 },
  ]) {
    assert.throws(() => validateChatRequest({
      method: 'POST', path: `/v1/moments/${moment}/comments`, body,
    }), { code: 'invalid_request' });
  }
  for (const body of [
    { hide_their_moments: true }, { hide_their_moments: 1, hide_my_moments: false },
    { hide_their_moments: true, hide_my_moments: false, extra: 1 },
  ]) {
    assert.throws(() => validateChatRequest({
      method: 'PUT', path: `/v1/moments/privacy/${user}`, body,
    }), { code: 'invalid_request' });
  }
  assert.throws(() => validateChatRequest({
    method: 'PUT', path: '/v1/moments/cover', body: { file_id: 'x' },
  }), { code: 'invalid_request' });
});

test('Files boundary accepts moment upload targets, contexts and video reads only', () => {
  for (const target of ['moment_image', 'moment_video', 'moment_cover']) {
    assert.deepEqual(validatePickUploadInput({ uploadId, target }), { uploadId, target });
    assert.equal(PURPOSE_BY_TARGET[target], 'moment');
    assert.equal(MAX_UPLOAD_BYTES[target], 25 * 1024 * 1024);
  }
  assert.deepEqual(validateFileContext({ kind: 'moment', momentId: moment }), { kind: 'moment', momentId: moment });
  assert.deepEqual(validateFileContext({ kind: 'moment_cover', userId: user }), { kind: 'moment_cover', userId: user });
  for (const bad of [
    { kind: 'moment', momentId: '01' }, { kind: 'moment' }, { kind: 'moment', momentId: moment, extra: 1 },
    { kind: 'moment_cover', userId: 'x' }, { kind: 'moment_cover' },
  ]) assert.equal(validateFileContext(bad), null);
  assert.deepEqual(
    validateReadVideoInput({ operationId, fileId: file, context: { kind: 'moment', momentId: moment } }),
    { operationId, fileId: file, context: { kind: 'moment', momentId: moment } },
  );
  assert.equal(validateReadVideoInput({
    operationId, fileId: file, context: { kind: 'moment_cover', userId: user },
  }), null);
  assert.equal(validateReadVideoInput({
    operationId, fileId: file, context: { kind: 'message', messageId: moment },
  }), null);
  const image = { id: file, name: 'a.png', content_type: 'image/png', size: 1, width: 1, height: 1, duration_ms: null, has_thumbnail: true };
  const video = { ...image, name: 'a.mp4', content_type: 'video/mp4' };
  assert.equal(isUploadViewSafeForTarget('moment_image', image), true);
  assert.equal(isUploadViewSafeForTarget('moment_cover', image), true);
  assert.equal(isUploadViewSafeForTarget('moment_image', video), false);
  assert.equal(isUploadViewSafeForTarget('moment_video', video), true);
  assert.equal(isUploadViewSafeForTarget('moment_video', image), false);
  assert.equal(isSafeVideoResponseMime('video/mp4'), true);
  assert.equal(isSafeVideoResponseMime('video/webm; codecs=vp9'), true);
  assert.equal(isSafeVideoResponseMime('video/quicktime'), false);
  assert.equal(isSafeVideoResponseMime('image/png'), false);
});

test('renderer bridge keeps file-grants and internal routes in Main', async () => {
  const policy = await readFile(new URL('../electron/chat-policy.mjs', import.meta.url), 'utf8');
  const runtime = await readFile(new URL('../electron/files-runtime.mjs', import.meta.url), 'utf8');
  const main = await readFile(new URL('../electron/main.ts', import.meta.url), 'utf8');
  const preload = await readFile(new URL('../electron/preload.ts', import.meta.url), 'utf8');
  assert.equal(policy.includes('/v1/moments/file-grants'), false);
  assert.equal(policy.includes('/internal/v1'), false);
  assert.ok(runtime.includes('/v1/moments/file-grants'));
  assert.ok(runtime.includes('socialEndpoint'));
  assert.equal(runtime.includes('grant: grant'), false);
  assert.ok(main.includes('socialEndpoint: endpoints.social'));
  assert.ok(main.includes('files:readVideo'));
  assert.ok(main.includes("media-src blob:"));
  assert.ok(preload.includes('readVideo'));
  assert.equal(preload.includes('file-grants'), false);
});
