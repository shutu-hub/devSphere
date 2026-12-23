import test from 'node:test';
import assert from 'node:assert/strict';
import {
  canonicalFileContent,
  isFileMessageContentType,
  isMessageContentType,
  isSafeImageMime,
  messagePreviewForContent,
  parseFileMessageContent,
  parseMessageContent,
} from '../src/shared/lib/file-content.ts';

const fileId = '9007199254740993001';

test('terminal call summaries use a read-only label in history and the room preview', () => {
  const type = 'rtc_call_summary';
  assert.equal(isMessageContentType(type), false);
  for (const [value, label] of [
    [{ media_kind: 'audio', outcome: 'connected', duration_seconds: 63 }, '语音通话 01:03'],
    [{ media_kind: 'video', outcome: 'connected', duration_seconds: 3602 }, '视频通话 1:00:02'],
    [{ media_kind: 'audio', outcome: 'missed', duration_seconds: null }, '语音通话未接听'],
    [{ media_kind: 'video', outcome: 'unconnected', duration_seconds: null }, '视频通话未接通'],
    [{ media_kind: 'audio', outcome: 'connected', duration_seconds: null }, '通话记录无法显示'],
    [{ media_kind: 'video', outcome: 'missed', duration_seconds: null, participant: fileId }, '通话记录无法显示'],
  ]) {
    const content = JSON.stringify(value);
    assert.deepEqual(parseMessageContent(type, content), { kind: 'call-summary', text: label });
    assert.equal(messagePreviewForContent(type, content, false), label);
  }
});

test('file message content is a single canonical file_id JSON object', () => {
  const content = canonicalFileContent(fileId);
  assert.equal(content, `{"file_id":"${fileId}"}`);
  assert.deepEqual(parseFileMessageContent(content), { ok: true, fileId });
  for (const bad of [
    `{"file_id": "${fileId}"}`,
    `{"file_id":"${fileId}","name":"x.png"}`,
    `{"file_id":${fileId}}`,
    `{"file_id":"01"}`,
    `{"file_id":"0"}`,
    `{"file_id":"9223372036854775808"}`,
    `{"file_id":"${fileId}","file_id":"${fileId}"}`,
    '[]', 'null', 'not json', 'x'.repeat(8193),
  ]) {
    assert.equal(parseFileMessageContent(bad).ok, false, bad.slice(0, 40));
  }
  assert.equal(parseFileMessageContent(JSON.stringify({ file_id: fileId })).ok, true);
});

test('only the four message content types and safe bitmap MIME types are known', () => {
  for (const type of ['text/plain', 'image', 'file', 'sticker']) assert.equal(isMessageContentType(type), true);
  for (const type of ['text/html', 'application/json', 'IMAGE', '']) assert.equal(isMessageContentType(type), false);
  for (const type of ['image', 'file', 'sticker']) assert.equal(isFileMessageContentType(type), true);
  assert.equal(isFileMessageContentType('text/plain'), false);
  for (const mime of ['image/png', 'image/jpeg', 'image/gif', 'image/webp']) assert.equal(isSafeImageMime(mime), true);
  for (const mime of ['image/svg+xml', 'text/html', 'application/octet-stream', null]) assert.equal(isSafeImageMime(mime), false);
});

test('message parsing and preview keep malformed/unknown content safe', () => {
  const content = canonicalFileContent(fileId);
  assert.deepEqual(parseMessageContent('text/plain', 'hi'), { kind: 'text', text: 'hi' });
  assert.deepEqual(parseMessageContent('image', content), { kind: 'file', contentType: 'image', fileId });
  assert.deepEqual(parseMessageContent('sticker', content), { kind: 'file', contentType: 'sticker', fileId });
  assert.deepEqual(parseMessageContent('file', '{"file_id":"x"}'), { kind: 'malformed', contentType: 'file' });
  assert.deepEqual(parseMessageContent('text/html', 'hi'), { kind: 'unsupported' });
  assert.equal(messagePreviewForContent('text/plain', 'hi', false), 'hi');
  assert.equal(messagePreviewForContent('image', content, false), '[图片]');
  assert.equal(messagePreviewForContent('file', content, false), '[文件]');
  assert.equal(messagePreviewForContent('sticker', content, false), '[表情]');
  assert.equal(messagePreviewForContent('text/html', 'hi', false), '暂不支持的消息');
  assert.equal(messagePreviewForContent('image', content, true), '消息已撤回');
});
