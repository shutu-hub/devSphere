import test from 'node:test';
import assert from 'node:assert/strict';
import { randomBytes } from 'node:crypto';
import { copyFile, mkdtemp, readFile, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import {
  api, bearer, createGroup, loginApi, makeFriends, registerApi, uniqueSuffix,
} from './chat-helpers.mjs';
import { FilesRuntime } from '../electron/files-runtime.mjs';

const identity = 'http://127.0.0.1:17001';
const collaboration = 'http://127.0.0.1:17002';
const files = 'http://127.0.0.1:17005';

function id() {
  return randomBytes(16).toString('hex');
}

function runtimeFor(token, options = {}) {
  const session = { accessToken: token, epoch: 1 };
  const waiters = new Map();
  let nextOpenPath = options.openPath ?? null;
  let nextSavePath = options.savePath ?? null;
  let saveCanceled = false;
  const events = [];
  const runtime = new FilesRuntime({
    endpoint: files,
    collaborationEndpoint: collaboration,
    getSession: () => session,
    refreshSession: async () => ({ ok: true }),
    emitUpload: event => {
      events.push(event);
      const waiter = waiters.get(event.uploadId);
      if (waiter && ['ready', 'failed', 'cancelled'].includes(event.type)) {
        waiters.delete(event.uploadId);
        waiter.resolve(event);
      }
    },
    dialogApi: {
      showOpenDialog: async () => ({
        canceled: !nextOpenPath,
        filePaths: nextOpenPath ? [nextOpenPath] : [],
      }),
      showSaveDialog: async () => ({
        canceled: saveCanceled,
        filePath: nextSavePath,
      }),
    },
    getWindow: () => null,
  });
  return {
    runtime,
    events,
    setOpenPath(value) { nextOpenPath = value; },
    setSavePath(value) { nextSavePath = value; },
    setSaveCanceled(value) { saveCanceled = value; },
    waitForUpload(uploadId) {
      return new Promise((resolve, reject) => {
        const timer = setTimeout(() => {
          waiters.delete(uploadId);
          reject(new Error(`upload ${uploadId} timed out`));
        }, 20000);
        waiters.set(uploadId, {
          resolve: event => { clearTimeout(timer); resolve(event); },
        });
      });
    },
  };
}

test('real Files Main runtime: upload, owned preview, message metadata/image, group avatar, save', { timeout: 180000 }, async () => {
  const suffix = uniqueSuffix();
  const password = 'files main password 123';
  const a = await registerApi(`filesa_${suffix}`, password, 'Files Alice');
  const b = await registerApi(`filesb_${suffix}`, password, 'Files Bob');
  const c = await registerApi(`filesc_${suffix}`, password, 'Files Carol');
  const loginA = await loginApi(`filesa_${suffix}`, password);
  const loginB = await loginApi(`filesb_${suffix}`, password);
  const loginC = await loginApi(`filesc_${suffix}`, password);
  await makeFriends(loginA.access_token, loginB.access_token, b.user.id);
  const group = await createGroup(loginA.access_token, `Files ${suffix}`, [b.user.id]);

  const temp = await mkdtemp(path.join(tmpdir(), 'syncwave-files-main-'));
  const iconSource = path.resolve('assets/icon.png');
  const imagePath = path.join(temp, `photo-${suffix}.png`);
  const filePath = path.join(temp, `note-${suffix}.txt`);
  const savePath = path.join(temp, 'saved-image.png');
  await copyFile(iconSource, imagePath);
  await writeFile(filePath, 'hello files runtime\n', 'utf8');
  const iconBytes = await readFile(iconSource);

  const client = runtimeFor(loginA.access_token);
  const uploadIds = {
    image: id(),
    file: id(),
    avatar: id(),
  };

  client.setOpenPath(imagePath);
  const imageReadyPromise = client.waitForUpload(uploadIds.image);
  const imagePick = await client.runtime.pickUpload({ uploadId: uploadIds.image, target: 'image' });
  assert.equal(imagePick.status, 'started');
  const imageReady = await imageReadyPromise;
  assert.equal(imageReady.type, 'ready');
  const imageFile = imageReady.file;
  assert.equal(imageFile.content_type, 'image/png');
  assert.equal(imageFile.size, iconBytes.length);
  assert.match(imageFile.id, /^[1-9][0-9]{0,18}$/);
  assert.equal(JSON.stringify(imageReady).includes(imagePath), false, 'upload event must not expose a local path');

  const owned = await client.runtime.readImage({
    operationId: id(), fileId: imageFile.id,
    context: { kind: 'owned_upload', uploadId: uploadIds.image }, variant: 'original',
  });
  assert.equal(owned.ok, true);
  assert.equal(owned.mime, 'image/png');
  assert.deepEqual(Buffer.from(owned.bytes), iconBytes);

  client.setOpenPath(filePath);
  const fileReadyPromise = client.waitForUpload(uploadIds.file);
  const filePick = await client.runtime.pickUpload({ uploadId: uploadIds.file, target: 'file' });
  assert.equal(filePick.status, 'started');
  const fileReady = await fileReadyPromise;
  assert.equal(fileReady.type, 'ready');
  const textFile = fileReady.file;
  assert.equal(textFile.content_type, 'application/octet-stream');
  assert.equal(client.events.some(event => event.uploadId === uploadIds.file && event.type === 'progress'), true);

  const ack = await api('collaboration', `/v1/rooms/${group.id}/messages`, {
    method: 'POST',
    headers: bearer(loginA.access_token),
    body: JSON.stringify({
      client_msg_id: id(), content_type: 'image', content: JSON.stringify({ file_id: imageFile.id }),
    }),
  });
  assert.match(ack.message_id, /^[1-9][0-9]{0,18}$/);
  const messageId = ack.message_id;

  client.setOpenPath(imagePath);
  const avatarReadyPromise = client.waitForUpload(uploadIds.avatar);
  const avatarPick = await client.runtime.pickUpload({ uploadId: uploadIds.avatar, target: 'room_avatar' });
  assert.equal(avatarPick.status, 'started');
  const avatarReady = await avatarReadyPromise;
  assert.equal(avatarReady.type, 'ready');
  const avatarFile = avatarReady.file;
  assert.equal(avatarFile.content_type, 'image/png');

  const detailBefore = await api('collaboration', `/v1/rooms/${group.id}`, {
    headers: { authorization: `Bearer ${loginA.access_token}` },
  });
  const patched = await api('collaboration', `/v1/rooms/${group.id}`, {
    method: 'PATCH',
    headers: bearer(loginA.access_token),
    body: JSON.stringify({
      expected_profile_version: detailBefore.profile_version,
      avatar_file_id: avatarFile.id,
    }),
  });
  assert.equal(patched.avatar_file_id, avatarFile.id);

  const metadata = await client.runtime.readFileMetadata({
    items: [
      { fileId: imageFile.id, context: { kind: 'message', messageId } },
      { fileId: avatarFile.id, context: { kind: 'room_avatar', roomId: group.id } },
    ],
  });
  assert.equal(metadata.ok, true);
  assert.equal(metadata.items[0].status, 'ok');
  assert.equal(metadata.items[0].view.id, imageFile.id);
  assert.equal(metadata.items[1].status, 'ok');
  assert.equal(metadata.items[1].view.id, avatarFile.id);

  const original = await client.runtime.readImage({
    operationId: id(), fileId: imageFile.id,
    context: { kind: 'message', messageId }, variant: 'original',
  });
  assert.equal(original.ok, true);
  assert.equal(original.mime, 'image/png');
  assert.deepEqual(Buffer.from(original.bytes), iconBytes);

  const roomAvatar = await client.runtime.readImage({
    operationId: id(), fileId: avatarFile.id,
    context: { kind: 'room_avatar', roomId: group.id }, variant: 'original',
  });
  assert.equal(roomAvatar.ok, true);
  assert.deepEqual(Buffer.from(roomAvatar.bytes), iconBytes);

  client.setSavePath(savePath);
  const saved = await client.runtime.saveFile({
    operationId: id(), fileId: imageFile.id, context: { kind: 'message', messageId },
  });
  assert.equal(saved.status, 'saved');
  assert.deepEqual(await readFile(savePath), iconBytes);

  const otherSavePath = path.join(temp, 'must-not-exist.png');
  client.setSavePath(otherSavePath);
  client.setSaveCanceled(true);
  const canceled = await client.runtime.saveFile({
    operationId: id(), fileId: imageFile.id, context: { kind: 'message', messageId },
  });
  assert.equal(canceled.status, 'cancelled');
  await assert.rejects(readFile(otherSavePath));
  client.setSaveCanceled(false);

  const outsider = runtimeFor(loginC.access_token);
  const denied = await outsider.runtime.readImage({
    operationId: id(), fileId: imageFile.id,
    context: { kind: 'message', messageId }, variant: 'original',
  });
  assert.equal(denied.ok, false);
  assert.equal(denied.error.code, 'file_unavailable');

  const member = runtimeFor(loginB.access_token);
  const memberAvatar = await member.runtime.readImage({
    operationId: id(), fileId: avatarFile.id,
    context: { kind: 'room_avatar', roomId: group.id }, variant: 'original',
  });
  assert.equal(memberAvatar.ok, true);
  assert.deepEqual(Buffer.from(memberAvatar.bytes), iconBytes);

  assert.ok(a.user.id);
  assert.ok(c.user.id);
  assert.ok(identity);
});
