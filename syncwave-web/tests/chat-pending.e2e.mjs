import test from 'node:test';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { open } from 'node:fs/promises';
import path from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import {
  appEnv, createGroup, launchApp, listMessages, loginApi, loginUi, makeFriends, registerApi, sendApi, services, uniqueSuffix,
} from './chat-helpers.mjs';
import { startCollaborationProxy } from './chat-collaboration-proxy.mjs';
import { chatFaultService } from './chat-fault-service.mjs';

const packedCandidate = process.env.SYNCWAVE_TEST_PENDING_PACKED_CANDIDATE === '1';

async function createPendingRoom(token, name, memberId) {
  if (!packedCandidate) return createGroup(token, name, [memberId]);

  assert.equal(services.collaboration, 'http://127.0.0.1:39296');
  assert.equal(services.realtime, 'http://127.0.0.1:39297');
  for (let attempt = 0; attempt < 40; attempt += 1) {
    const room = await createGroup(token, `${name} ${attempt}`, [memberId]);
    let hash = 14695981039346656037n;
    for (const byte of Buffer.from(room.id)) hash = BigInt.asUintN(64, (hash ^ BigInt(byte)) * 1099511628211n);
    if (hash % 32n >= 16n) return room;
  }
  assert.fail('no pending fixture room is owned by the isolated candidate');
}

test('composer accepts a new draft while a real send response is delayed', { timeout: 60000 }, async t => {
  const suffix = uniqueSuffix();
  const username = `drafta_${suffix}`;
  const password = 'composer delay password 123';
  const group = `Draft ${suffix}`;
  await registerApi(username, password);
  const friend = await registerApi(`draftb_${suffix}`, password);
  const owner = await loginApi(username, password);
  const member = await loginApi(friend.user.username, password);
  await makeFriends(owner.access_token, member.access_token, friend.user.id);
  const room = await createPendingRoom(owner.access_token, group, friend.user.id);
  const proxy = await startCollaborationProxy({ upstream: services.collaboration });
  t.after(() => proxy.close());
  const app = await launchApp(appEnv({ SYNCWAVE_COLLABORATION_ENDPOINT: proxy.url }));
  t.after(() => app.close());
  const page = await app.firstWindow();
  await loginUi(page, username, password);
  await page.locator(`[data-room-id="${room.id}"]`).click();
  const composer = page.getByLabel('输入消息');
  await composer.fill('第一条真实消息');
  const delayed = proxy.holdNextSend(room.id, 3000);
  await composer.press('Enter');
  const accepted = await delayed;
  assert.equal(accepted.status, 200);
  assert.equal(await composer.isEnabled(), true, 'input stays available during delayed HTTP acknowledgment');
  assert.equal(await composer.inputValue(), '', 'the durable pending entry commits the original draft');
  await composer.fill('下一条新草稿');
  const send = page.getByRole('button', { name: '发送', exact: true });
  await send.waitFor();
  assert.equal(await composer.inputValue(), '下一条新草稿', 'the first acknowledgment never clears the new draft');
  const next = proxy.holdNextSend(room.id, 0);
  await send.click();
  assert.equal((await next).status, 200);
  const historyDeadline = Date.now() + 10000;
  let history;
  do {
    history = await listMessages(owner.access_token, room.id);
    if (history.items.length >= 2) break;
    await sleep(200);
  } while (Date.now() < historyDeadline);
  assert.equal(history.items.filter(message => message.content === '第一条真实消息').length, 1);
  assert.equal(history.items.filter(message => message.content === '下一条新草稿').length, 1);
  await page.reload();
  await page.locator(`[data-room-id="${room.id}"]`).click();
  const messages = page.locator('[data-message-id]');
  await messages.filter({ hasText: '下一条新草稿' }).waitFor();
  assert.equal(await messages.filter({ hasText: '第一条真实消息' }).count(), 1);
  assert.equal(await messages.filter({ hasText: '下一条新草稿' }).count(), 1);
});

test('real IndexedDB failure blocks sending and keeps the draft visible', { timeout: 120000 }, async t => {
  const suffix = uniqueSuffix();
  const userA = `storea_${suffix}`;
  const userB = `storeb_${suffix}`;
  const password = 'storage failure password 123';
  const group = `Storage ${suffix}`;
  await registerApi(userA, password);
  const b = await registerApi(userB, password);
  const login = await loginApi(userA, password);
  const loginB = await loginApi(userB, password);
  await makeFriends(login.access_token, loginB.access_token, b.user.id);
  const room = await createPendingRoom(login.access_token, group, b.user.id);
  const app = await launchApp(appEnv());
  t.after(async () => { await app.close().catch(() => {}); });
  const page = await app.firstWindow();
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  page.on('console', message => { if (message.type() === 'error') errors.push(message.text()); });
  await loginUi(page, userA, password);
  await page.addInitScript(() => {
    Object.defineProperty(IDBFactory.prototype, 'open', {
      configurable: true,
      value: function open() { throw new Error('IndexedDB disabled by storage failure test'); },
    });
  });
  await page.reload();
  await page.getByRole('heading', { name: '消息' }).waitFor({ timeout: 30000 });
  await page.locator(`[data-room-id="${room.id}"]`).click();
  await page.getByRole('alert').filter({ hasText: '无法读取本地待发消息。' }).waitFor({ timeout: 20000 });
  const composer = page.getByLabel('输入消息');
  await composer.fill('storage blocked');
  await page.getByRole('button', { name: '发送', exact: true }).click();
  await page.getByRole('alert').filter({ hasText: '消息无法保存到本地，未发送。' }).waitFor({ timeout: 20000 });
  assert.equal(await composer.inputValue(), 'storage blocked');
  const recent = await listMessages(login.access_token, room.id);
  assert.equal(recent.items.some(message => message.content === 'storage blocked'), false);
  assert.deepEqual(errors, []);
});

test('real collaboration outage: reload recovery and explicit same-id retry', { timeout: 180000 }, async t => {
  const collaboration = packedCandidate ? ownedCollaboration(t) : chatFaultService({
    role: 'collaboration', endpoint: services.collaboration,
    container: process.env.SYNCWAVE_COLLABORATION_CONTAINER ?? 'syncwave-s1-collaboration-app',
  });
  if (packedCandidate) await collaboration.start();
  const suffix = uniqueSuffix();
  const userA = `outagea_${suffix}`;
  const userB = `outageb_${suffix}`;
  const password = 'outage chat password 123';
  const group = `Outage ${suffix}`;
  await registerApi(userA, password);
  const b = await registerApi(userB, password);
  const login = await loginApi(userA, password);
  const loginB = await loginApi(userB, password);
  await makeFriends(login.access_token, loginB.access_token, b.user.id);
  const room = await createPendingRoom(login.access_token, group, b.user.id);
  await sendApi(login.access_token, room.id, 'before outage');
  const app = await launchApp(appEnv());
  t.after(async () => { await app.close().catch(() => {}); });
  let collaborationStopped = false;
  t.after(async () => {
    if (collaborationStopped && !packedCandidate) {
      await collaboration.start();
    }
  });
  const page = await app.firstWindow();
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  page.on('console', message => { if (message.type() === 'error') errors.push(message.text()); });
  await loginUi(page, userA, password);
  const roomButton = page.locator(`[data-room-id="${room.id}"]`);
  await roomButton.click();
  await page.getByRole('log', { name: '消息列表' }).getByText('before outage', { exact: true }).waitFor({ timeout: 20000 });
  collaborationStopped = true;
  await collaboration.stop();
  await page.getByLabel('输入消息').fill('pending outage');
  await page.getByRole('button', { name: '发送', exact: true }).click();
  await page.getByRole('log', { name: '消息列表' }).getByText('待确认', { exact: true }).waitFor({ timeout: 20000 });
  const pending = page.locator('[data-client-msg-id]').filter({ hasText: 'pending outage' });
  const pendingKey = await pending.getAttribute('data-client-msg-id');
  assert.match(pendingKey, /^[0-9a-f-]{16,64}$/);
  await page.reload();
  await page.getByRole('heading', { name: '消息' }).waitFor({ timeout: 30000 });
  await collaboration.start();
  collaborationStopped = false;
  if (!(await roomButton.isVisible().catch(() => false))) {
    const retry = page.getByRole('button', { name: '重试', exact: true }).first();
    if (await retry.count()) await retry.click();
  }
  await roomButton.waitFor({ timeout: 30000 });
  await roomButton.click();
  const log = page.getByRole('log', { name: '消息列表' });
  await log.getByText('待确认', { exact: true }).waitFor({ timeout: 20000 });
  assert.equal(await pending.getAttribute('data-client-msg-id'), pendingKey);
  await log.getByRole('button', { name: '重试', exact: true }).click();
  await page.locator('[data-message-id]').filter({ hasText: 'pending outage' }).waitFor({ timeout: 30000 });
  const recent = await listMessages(login.access_token, room.id);
  assert.deepEqual(recent.items.filter(message => message.content === 'pending outage').map(message => message.client_msg_id), [pendingKey]);
  assert.deepEqual(errors, []);
});

function ownedCollaboration(t) {
  const executable = process.env.SYNCWAVE_TEST_PENDING_COLLABORATION_EXE;
  const directory = process.env.SYNCWAVE_TEST_PENDING_EVIDENCE;
  const config = JSON.parse(process.env.SYNCWAVE_TEST_PENDING_COLLABORATION_ENV ?? '{}');
  assert.ok(executable && path.isAbsolute(executable) && path.basename(executable) === 'collaboration-server.exe');
  assert.ok(directory && path.isAbsolute(directory));
  assert.equal(services.collaboration, 'http://127.0.0.1:39296');
  assert.equal(config.SYNCWAVE_BIND, '127.0.0.1:39296');
  assert.equal(config.SYNCWAVE_NATS_URL, 'nats://127.0.0.1:38222');
  assert.equal(config.SYNCWAVE_MESSAGE_SHARDS, '32');
  const env = Object.fromEntries(Object.entries(process.env).filter(([name]) =>
    !name.startsWith('SYNCWAVE_') && !name.startsWith('OPENAI_API_KEY') && name !== 'PGPASSWORD'));
  let child;
  let ended;
  let epoch = 0;
  async function stop() {
    if (!child) return;
    if (child.pid && child.exitCode === null && child.signalCode === null) child.kill();
    await ended;
    console.log(JSON.stringify({ stage: 'owned Collaboration stopped', pid: child.pid }));
    child = undefined;
  }
  t.after(stop);
  return {
    stop,
    async start() {
      assert.equal(child, undefined);
      const output = await open(path.join(directory, `owned-collaboration-${++epoch}.log`), 'wx');
      child = spawn(executable, [], { windowsHide: true, env: { ...env, ...config }, stdio: ['ignore', output.fd, output.fd] });
      ended = once(child, 'exit').finally(() => output.close());
      void ended.catch(() => {});
      const deadline = Date.now() + 20000;
      do {
        assert.ok(child.pid && child.exitCode === null, 'owned Collaboration exited before readiness');
        const response = await fetch(`${services.collaboration}/health/ready`, { signal: AbortSignal.timeout(1500) }).catch(() => null);
        if (response?.ok) {
          console.log(JSON.stringify({ stage: 'owned Collaboration ready', pid: child.pid }));
          return;
        }
        await sleep(100);
      } while (Date.now() < deadline);
      assert.fail('owned Collaboration did not become ready');
    },
  };
}
