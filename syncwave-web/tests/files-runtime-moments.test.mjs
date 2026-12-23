import test from 'node:test';
import assert from 'node:assert/strict';
import http from 'node:http';
import fs from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import { FilesRuntime } from '../electron/files-runtime.mjs';

const token = 'test-access-token';
const file = '9007199254740993003';
const moment = '9007199254740993004';
const user = '9007199254740993005';
const message = '9007199254740993006';
const uploadId = 'a'.repeat(32);
const operationId = 'b'.repeat(32);
const grant = `v1.${'g'.repeat(32)}`;
const expiresAt = '2026-12-18T08:00:00Z';

async function listen(t, handler) {
  const server = http.createServer(handler);
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  t.after(() => new Promise(resolve => { server.closeAllConnections(); server.close(resolve); }));
  return { url: `http://127.0.0.1:${server.address().port}`, server };
}

function json(res, status, body) {
  res.statusCode = status;
  res.setHeader('Content-Type', 'application/json');
  res.end(JSON.stringify(body));
}

function readBody(req) {
  return new Promise(resolve => {
    const chunks = [];
    req.on('data', chunk => chunks.push(chunk));
    req.on('end', () => resolve(Buffer.concat(chunks).toString('utf8')));
  });
}

async function createHarness(t, options = {}) {
  const socialCalls = [];
  const collaborationCalls = [];
  const filesCalls = [];
  const uploads = [];
  const fileResponses = new Map([
    [file, { contentType: 'image/png', bytes: Buffer.from('png!') }],
    ['9007199254740993007', { contentType: 'video/mp4', bytes: Buffer.from('mp4!') }],
    ['9007199254740993008', { contentType: 'image/png', bytes: Buffer.from('png!') }],
    ['9007199254740993009', { contentType: 'image/png', bytes: Buffer.from('png!') }],
  ]);
  const expiredCalls = new Map();
  const social = await listen(t, async (req, res) => {
    const body = await readBody(req);
    socialCalls.push({
      method: req.method,
      url: req.url,
      authorization: req.headers.authorization,
      body: body ? JSON.parse(body) : null,
    });
    if (req.method !== 'POST' || req.url !== '/v1/moments/file-grants') {
      return json(res, 404, { error: { code: 'not_found', message: 'no' } });
    }
    const payload = JSON.parse(body);
    const grants = payload.items
      .filter(item => !options.omitGrants || !options.omitGrants.includes(item.file_id))
      .map(item => ({ file_id: item.file_id, grant, expires_at: expiresAt }));
    return json(res, 200, { grants });
  });
  const collaboration = await listen(t, async (req, res) => {
    const body = await readBody(req);
    collaborationCalls.push({
      method: req.method, url: req.url, authorization: req.headers.authorization,
      body: body ? JSON.parse(body) : null,
    });
    if (req.method !== 'POST' || req.url !== '/v1/file-grants') {
      return json(res, 404, { error: { code: 'not_found', message: 'no' } });
    }
    const payload = JSON.parse(body);
    return json(res, 200, {
      grants: payload.items.map(item => ({ file_id: item.file_id, grant, expires_at: expiresAt })),
    });
  });
  const files = await listen(t, async (req, res) => {
    if (req.method === 'POST' && req.url === '/v1/files') {
      const body = await readBody(req);
      const filename = decodeURIComponent(req.headers['x-syncwave-filename'] ?? '');
      uploads.push({
        purpose: req.headers['x-syncwave-purpose'],
        filename,
        authorization: req.headers.authorization,
        bytes: body.length,
      });
      const contentType = filename.endsWith('.mp4') ? 'video/mp4' : 'image/png';
      const image = contentType.startsWith('image/');
      return json(res, 201, {
        id: '9007199254740993010',
        name: filename,
        content_type: contentType,
        size: Math.max(1, body.length),
        width: image ? 10 : null,
        height: image ? 10 : null,
        duration_ms: image ? null : 1000,
        has_thumbnail: image,
      });
    }
    const match = /^\/v1\/files\/([1-9][0-9]+)\/(content|thumbnail)$/.exec(req.url ?? '');
    if (req.method === 'GET' && match) {
      filesCalls.push({
        fileId: match[1],
        variant: match[2],
        authorization: req.headers.authorization,
        grant: req.headers['x-syncwave-file-grant'],
      });
      const id = match[1];
      if (id === '9007199254740993009') {
        const count = (expiredCalls.get(id) ?? 0) + 1;
        expiredCalls.set(id, count);
        if (count === 1) {
          return json(res, 401, { error: { code: 'file_grant_expired', message: 'expired' } });
        }
      }
      const response = fileResponses.get(id);
      if (!response) return json(res, 404, { error: { code: 'file_unavailable', message: 'no' } });
      res.statusCode = 200;
      res.setHeader('Content-Type', response.contentType);
      res.end(response.bytes);
      return;
    }
    return json(res, 404, { error: { code: 'not_found', message: 'no' } });
  });
  const events = [];
  let eventTarget = null;
  const runtime = new FilesRuntime({
    endpoint: files.url,
    collaborationEndpoint: collaboration.url,
    socialEndpoint: social.url,
    getSession: () => ({ accessToken: token, epoch: 1 }),
    refreshSession: async () => ({ ok: false, error: { code: 'invalid_refresh_token' } }),
    emitUpload: event => {
      events.push(event);
      if ((event?.type === 'ready' || event?.type === 'failed' || event?.type === 'cancelled') && eventTarget) {
        const target = eventTarget;
        eventTarget = null;
        target(event);
      }
    },
    dialogApi: {
      showOpenDialog: async () => ({ canceled: false, filePaths: options.filePaths ?? [] }),
      showSaveDialog: async () => ({ canceled: true }),
    },
    getWindow: () => null,
  });
  function waitEvent() {
    return new Promise(resolve => {
      const already = events.find(event => event.type === 'ready' || event.type === 'failed' || event.type === 'cancelled');
      if (already) {
        events.length = 0;
        resolve(already);
        return;
      }
      eventTarget = event => { events.length = 0; resolve(event); };
    });
  }
  return { runtime, socialCalls, collaborationCalls, filesCalls, uploads, social, files, waitEvent };
}

test('moment image reads request a Social grant and never touch collaboration', async t => {
  const harness = await createHarness(t);
  const result = await harness.runtime.readImage({
    operationId,
    fileId: file,
    context: { kind: 'moment', momentId: moment },
    variant: 'original',
  });
  assert.equal(result.ok, true);
  assert.equal(result.mime, 'image/png');
  assert.equal(Buffer.from(result.bytes).toString(), 'png!');
  assert.equal(Object.keys(result).some(key => key.includes('grant') || key.includes('token')), false);
  assert.equal(harness.socialCalls.length, 1);
  assert.equal(harness.socialCalls[0].url, '/v1/moments/file-grants');
  assert.equal(harness.socialCalls[0].authorization, `Bearer ${token}`);
  assert.deepEqual(harness.socialCalls[0].body, {
    items: [{ file_id: file, context: { kind: 'moment', moment_id: moment } }],
  });
  assert.equal(harness.collaborationCalls.length, 0);
  assert.equal(harness.filesCalls.length, 1);
  assert.equal(harness.filesCalls[0].grant, grant);
  assert.equal(harness.filesCalls[0].authorization, `Bearer ${token}`);
});

test('moment cover context is mapped to the Social cover grant body', async t => {
  const harness = await createHarness(t);
  const result = await harness.runtime.readImage({
    operationId,
    fileId: file,
    context: { kind: 'moment_cover', userId: user },
    variant: 'thumbnail',
  });
  assert.equal(result.ok, true);
  assert.deepEqual(harness.socialCalls[0].body, {
    items: [{ file_id: file, context: { kind: 'moment_cover', user_id: user } }],
  });
  assert.equal(harness.filesCalls[0].variant, 'thumbnail');
  assert.equal(harness.collaborationCalls.length, 0);
});

test('moment video reads require the moment context, bounded MIME and grant expiry reacquisition', async t => {
  const harness = await createHarness(t);
  const video = await harness.runtime.readVideo({
    operationId,
    fileId: '9007199254740993007',
    context: { kind: 'moment', momentId: moment },
  });
  assert.equal(video.ok, true);
  assert.equal(video.mime, 'video/mp4');
  assert.equal(Buffer.from(video.bytes).toString(), 'mp4!');

  const wrongContext = await harness.runtime.readVideo({
    operationId,
    fileId: '9007199254740993007',
    context: { kind: 'moment_cover', userId: user },
  });
  assert.equal(wrongContext.ok, false);
  assert.equal(wrongContext.error.code, 'invalid_request');

  const wrongMime = await harness.runtime.readVideo({
    operationId,
    fileId: '9007199254740993008',
    context: { kind: 'moment', momentId: moment },
  });
  assert.equal(wrongMime.ok, false);
  assert.equal(wrongMime.error.code, 'unsupported_media_type');

  const before = harness.socialCalls.length;
  const expired = await harness.runtime.readImage({
    operationId,
    fileId: '9007199254740993009',
    context: { kind: 'moment', momentId: moment },
    variant: 'original',
  });
  assert.equal(expired.ok, true);
  assert.equal(harness.socialCalls.length, before + 2);
  assert.equal(harness.filesCalls.filter(call => call.fileId === '9007199254740993009').length, 2);
});

test('existing message contexts still request collaboration grants', async t => {
  const harness = await createHarness(t);
  const result = await harness.runtime.readImage({
    operationId,
    fileId: file,
    context: { kind: 'message', messageId: message },
    variant: 'original',
  });
  assert.equal(result.ok, true);
  assert.equal(harness.socialCalls.length, 0);
  assert.equal(harness.collaborationCalls.length, 1);
  assert.equal(harness.collaborationCalls[0].url, '/v1/file-grants');
  assert.deepEqual(harness.collaborationCalls[0].body, {
    items: [{ file_id: file, context: { kind: 'message', message_id: message } }],
  });
});

test('omitted grants are unavailable and never request Files content', async t => {
  const harness = await createHarness(t, { omitGrants: [file] });
  const result = await harness.runtime.readImage({
    operationId,
    fileId: file,
    context: { kind: 'moment', momentId: moment },
    variant: 'original',
  });
  assert.equal(result.ok, false);
  assert.equal(result.error.code, 'file_unavailable');
  assert.equal(harness.filesCalls.length, 0);
});

test('moment uploads use purpose moment and reject a video target with image bytes', async t => {
  const directory = await fs.mkdtemp(path.join(os.tmpdir(), 'syncwave-moments-'));
  t.after(() => fs.rm(directory, { recursive: true, force: true }));
  const pngPath = path.join(directory, 'photo.png');
  await fs.writeFile(pngPath, Buffer.from('png-bytes'));

  const pickHarness = await createHarness(t, { filePaths: [pngPath] });
  const started = await pickHarness.runtime.pickUpload({ uploadId, target: 'moment_image' });
  assert.equal(started.status, 'started');
  const ready = await pickHarness.waitEvent();
  assert.equal(ready.type, 'ready');
  assert.equal(pickHarness.uploads.length, 1);
  assert.equal(pickHarness.uploads[0].purpose, 'moment');
  assert.equal(pickHarness.uploads[0].authorization, `Bearer ${token}`);
  assert.equal(pickHarness.uploads[0].filename, 'photo.png');

  const videoHarness = await createHarness(t, { filePaths: [pngPath] });
  const videoStarted = await videoHarness.runtime.pickUpload({
    uploadId: 'c'.repeat(32),
    target: 'moment_video',
  });
  assert.equal(videoStarted.status, 'started');
  const failed = await videoHarness.waitEvent();
  assert.equal(failed.type, 'failed');
  assert.equal(failed.error.code, 'unsupported_media_type');
  assert.equal(failed.retryable, false);
  assert.equal(videoHarness.uploads[0].purpose, 'moment');
});
