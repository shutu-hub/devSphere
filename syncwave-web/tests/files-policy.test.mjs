import test from 'node:test';
import assert from 'node:assert/strict';
import {
  filesEndpointFromEnv,
  fileError,
  grantErrorFromStatus,
  isRetryableFileError,
  isSafeImageResponseMime,
  parseErrorCode,
  parseGrantResponse,
  parseMetadataResponse,
  parseStickerPacksResponse,
  readErrorFromStatus,
  safeDisplayName,
  uploadErrorFromStatus,
  validateFileContext,
  validateFileView,
  validateMetadataInput,
  validatePickUploadInput,
  validateReadImageInput,
  validateRetryUploadInput,
  validateSaveFileInput,
  validateStickerPacksInput,
} from '../electron/files-policy.mjs';

const file = '9007199254740993001';
const user = '9007199254740993002';
const message = '9007199254740993003';
const other = '9007199254740993004';
const uploadId = 'a'.repeat(32);
const operationId = 'b'.repeat(32);
const view = {
  id: file, name: 'photo.png', content_type: 'image/png', size: 123,
  width: 10, height: 10, duration_ms: null, has_thumbnail: true,
};

test('published pack reads have their own bounded cursor and thumbnail-only context', () => {
  assert.deepEqual(validateStickerPacksInput({ operationId, after: null }), { operationId, after: null });
  assert.equal(validateStickerPacksInput({ operationId, after: '01' }), null);
  assert.equal(validateStickerPacksInput({ operationId, after: null, path: '/v1/files' }), null);
  const thumbnail = { operationId, fileId: file, context: { kind: 'sticker_pack' }, variant: 'thumbnail' };
  assert.deepEqual(validateReadImageInput(thumbnail), thumbnail);
  assert.equal(validateReadImageInput({ ...thumbnail, variant: 'original' }), null);
  assert.equal(validateSaveFileInput({ operationId, fileId: file, context: thumbnail.context }), null);
  assert.equal(validateMetadataInput({ items: [{ fileId: file, context: thumbnail.context }] }), null);

  const item = { file_id: file, title: '庆祝', keywords: ['祝贺', '派对'] };
  const pack = { id: message, slug: 'fluent-everyday', title: '日常', items: [item] };
  assert.deepEqual(parseStickerPacksResponse({ packs: [pack], next_after: null }, null), { packs: [pack], nextAfter: null });
  assert.equal(parseStickerPacksResponse({ packs: [pack], next_after: message }, null), null);
  assert.equal(parseStickerPacksResponse({ packs: [pack], next_after: null }, message), null);
  assert.equal(parseStickerPacksResponse({ packs: [{ ...pack, items: [item, item] }], next_after: null }, null), null);
});

test('Files endpoint uses the loopback process-owned default and rejects arbitrary targets', () => {
  assert.equal(filesEndpointFromEnv({}), 'http://127.0.0.1:17005');
  assert.equal(filesEndpointFromEnv({ SYNCWAVE_FILES_ENDPOINT: 'http://127.0.0.1:17099' }), 'http://127.0.0.1:17099');
  for (const value of [
    'http://example.test:17005', 'http://localhost:17005', 'https://127.0.0.1:17005',
    'http://user:pass@127.0.0.1:17005', 'http://127.0.0.1:17005/path', 'http://127.0.0.1:80', 'http://127.0.0.1',
  ]) {
    assert.throws(() => filesEndpointFromEnv({ SYNCWAVE_FILES_ENDPOINT: value }), /Invalid loopback endpoint/);
  }
});

test('narrow IPC policy validates opaque handles, targets, contexts and exact keys', () => {
  assert.deepEqual(validatePickUploadInput({ uploadId, target: 'image' }), { uploadId, target: 'image' });
  for (const target of ['image', 'file', 'sticker', 'room_avatar']) {
    assert.equal(validatePickUploadInput({ uploadId, target }).target, target);
  }
  for (const bad of [
    null, [], {}, { uploadId, target: 'message' }, { uploadId: 'short', target: 'file' },
    { uploadId, target: 'file', path: '/tmp/a' }, { uploadId: `${uploadId}!`, target: 'file' },
  ]) assert.equal(validatePickUploadInput(bad), null);
  assert.deepEqual(validateRetryUploadInput({ uploadId, retryOf: 'c'.repeat(32) }), {
    uploadId, retryOf: 'c'.repeat(32),
  });
  assert.equal(validateRetryUploadInput({ uploadId, retryOf: uploadId }), null);
  assert.equal(validateRetryUploadInput({ uploadId }), null);

  assert.deepEqual(validateFileContext({ kind: 'message', messageId: message }), { kind: 'message', messageId: message });
  assert.deepEqual(validateFileContext({ kind: 'room_avatar', roomId: other }), { kind: 'room_avatar', roomId: other });
  assert.deepEqual(validateFileContext({ kind: 'sticker_favorite' }), { kind: 'sticker_favorite' });
  for (const bad of [
    null, { kind: 'owned_upload', uploadId }, { kind: 'message', messageId: message, extra: 1 },
    { kind: 'message', messageId: '01' }, { kind: 'room_avatar', roomId: user, kind2: 'x' },
    { kind: 'sticker_favorite', fileId: file }, { kind: 'sticker_pack' },
  ]) assert.equal(validateFileContext(bad), null);
  assert.deepEqual(validateSaveFileInput({ operationId, fileId: file, context: { kind: 'message', messageId: message } }), {
    operationId, fileId: file, context: { kind: 'message', messageId: message },
  });
  assert.equal(validateSaveFileInput({
    operationId, fileId: file, context: { kind: 'owned_upload', uploadId },
  }), null);
  assert.equal(validateReadImageInput({
    operationId, fileId: file, context: { kind: 'owned_upload', uploadId }, variant: 'thumbnail',
  }).context.kind, 'owned_upload');
  assert.equal(validateReadImageInput({
    operationId, fileId: file, context: { kind: 'sticker_favorite' }, variant: 'thumbnail',
  }).context.kind, 'sticker_favorite');
  assert.equal(validateReadImageInput({
    operationId, fileId: file, context: { kind: 'message', messageId: message }, variant: 'other',
  }), null);
});

test('metadata batching is bounded, unique, and accepts message/room_avatar/sticker_favorite contexts', () => {
  const items = [
    { fileId: file, context: { kind: 'message', messageId: message } },
    { fileId: other, context: { kind: 'room_avatar', roomId: user } },
    { fileId: '9007199254740993005', context: { kind: 'sticker_favorite' } },
  ];
  assert.deepEqual(validateMetadataInput({ items }), items);
  assert.equal(validateMetadataInput({ items: [] }), null);
  assert.equal(validateMetadataInput({ items: [...items, items[0]] }), null, 'duplicate file ids are rejected');
  assert.equal(validateMetadataInput({ items: Array.from({ length: 51 }, (_, index) => ({
    fileId: String(9007199254740993000n + BigInt(index)),
    context: { kind: 'message', messageId: message },
  })) }), null);
  assert.equal(validateMetadataInput({ items: [{ fileId: file, context: { kind: 'message', messageId: message }, grant: 'x' }] }), null);
  assert.equal(validateMetadataInput({ items: [{ fileId: file, context: { kind: 'owned_upload', uploadId } }] }), null);
});

test('Files response parsing validates views, grants, and safe MIME types', () => {
  assert.deepEqual(validateFileView(view), view);
  for (const bad of [
    { ...view, id: '01a27d62-7daf-7c73-ab5f-6c8e4709ac11' }, { ...view, size: 0 },
    { ...view, width: 10, height: null }, { ...view, width: -1 }, { ...view, name: '' },
    { ...view, name: 'x'.repeat(201) }, { ...view, content_type: '' }, { ...view, extra: 1 },
    { ...view, duration_ms: 0 }, { ...view, duration_ms: 'x' },
    { ...view, has_thumbnail: 'yes' },
  ]) assert.equal(validateFileView(bad), null, JSON.stringify(bad).slice(0, 80));
  assert.deepEqual(parseMetadataResponse({ files: [view] }), [view]);
  assert.equal(parseMetadataResponse({ files: [{ ...view, size: 'x' }] }), null);
  const grant = { file_id: file, grant: 'v1.payload.signature', expires_at: '2026-12-17T00:00:30Z' };
  const grants = parseGrantResponse({ grants: [grant] });
  assert.equal(grants.get(file), grant.grant);
  assert.equal(grants.get(other), undefined);
  for (const bad of [
    { grants: [{ ...grant, grant: 'v2.x.y' }] },
    { grants: [{ ...grant, grant: 'v1.x' }] },
    { grants: [{ ...grant, extra: 1 }] },
    { grants: [{ ...grant, expires_at: 'tomorrow' }] },
    { grants: [grant, { ...grant, file_id: other }, grant] },
  ]) assert.equal(parseGrantResponse(bad), null, JSON.stringify(bad).slice(0, 80));
  assert.equal(isSafeImageResponseMime('image/png'), true);
  assert.equal(isSafeImageResponseMime('image/png; charset=binary'), true);
  assert.equal(isSafeImageResponseMime('image/svg+xml'), false);
  assert.equal(isSafeImageResponseMime('application/octet-stream'), false);
});

test('stable file errors and display-name sanitization do not leak internal details', () => {
  assert.equal(fileError('file_unavailable').message, '文件不可用。');
  assert.equal(fileError('not_a_code').code, 'invalid_request');
  assert.equal(parseErrorCode('{"error":{"code":"file_grant_expired"}}'), 'file_grant_expired');
  assert.equal(parseErrorCode('<html>'), null);
  assert.equal(uploadErrorFromStatus(413, null).code, 'file_too_large');
  assert.equal(uploadErrorFromStatus(415, 'unsupported_media_type').code, 'unsupported_media_type');
  assert.equal(uploadErrorFromStatus(400, 'image_invalid').code, 'image_invalid');
  assert.equal(uploadErrorFromStatus(503, null).code, 'dependency_unavailable');
  assert.equal(readErrorFromStatus(404, 'file_not_found').code, 'file_unavailable');
  assert.equal(readErrorFromStatus(401, 'file_grant_expired').code, 'file_unavailable');
  assert.equal(readErrorFromStatus(401, 'unauthorized').code, 'unauthorized');
  assert.equal(grantErrorFromStatus(400).code, 'invalid_request');
  assert.equal(grantErrorFromStatus(503).code, 'dependency_unavailable');
  assert.equal(isRetryableFileError('network_error'), true);
  assert.equal(isRetryableFileError('file_unavailable'), false);
  assert.equal(safeDisplayName('../../etc/passwd'), '.._.._etc_passwd');
  assert.equal(safeDisplayName('a\r\nb'), 'a__b');
  assert.equal(safeDisplayName('.'), '文件');
  assert.equal(safeDisplayName('x'.repeat(300)).length, 200);
});
