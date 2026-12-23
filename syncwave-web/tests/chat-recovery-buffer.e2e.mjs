import test from 'node:test';
import assert from 'node:assert/strict';
import {
  appEnv, createGroup, launchApp, loginApi, loginUi, makeFriends, registerApi, sendApi, services, uniqueSuffix,
} from './chat-helpers.mjs';
import { startCollaborationProxy } from './chat-collaboration-proxy.mjs';
import { contrast } from './contrast.mjs';

test('real delayed history keeps a streamed WS frame in the bounded recovery buffer', { timeout: 90000 }, async t => {
  const suffix = uniqueSuffix();
  const userA = `buffer_${suffix}`;
  const userB = `buffeb_${suffix}`;
  const password = 'recovery buffer password 123';
  const groupName = `Buffer ${suffix}`;
  const initialText = `initial ${suffix}`;
  const bufferedText = `buffered ${suffix}`;
  await registerApi(userA, password);
  const b = await registerApi(userB, password);
  const loginA = await loginApi(userA, password);
  const loginB = await loginApi(userB, password);
  await makeFriends(loginA.access_token, loginB.access_token, b.user.id);
  const room = await createGroup(loginA.access_token, groupName, [b.user.id]);
  await sendApi(loginA.access_token, room.id, initialText);
  const collaboration = await startCollaborationProxy({ upstream: services.collaboration });
  const app = await launchApp(appEnv({ SYNCWAVE_COLLABORATION_ENDPOINT: collaboration.url }));
  t.after(async () => {
    await app.close().catch(() => {});
    await collaboration.close();
  });
  const page = await app.firstWindow();
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  page.on('console', message => { if (message.type() === 'error') errors.push(message.text()); });
  await loginUi(page, userA, password);
  await page.getByRole('button', { name: new RegExp(groupName) }).waitFor({ timeout: 20000 });
  const deadline = Date.now() + 10000;
  while (Date.now() < deadline) {
    const state = await page.evaluate(() => window.syncwave.chat.realtime.connect());
    if (state.state === 'open') break;
    await page.waitForTimeout(200);
  }
  const heldPromise = collaboration.holdNextHistory(room.id, 6000);
  await page.getByRole('button', { name: new RegExp(groupName) }).click();
  const held = await heldPromise;
  assert.equal(held.status, 200);
  assert.ok(held.body.includes(initialText));
  assert.equal(held.body.includes(bufferedText), false);
  await page.getByText('正在加载消息…', { exact: true }).waitFor({ timeout: 5000 });
  await contrast(page, 'state-loading');
  await page.screenshot({ path: 'test-results/chat-state-loading.png' });
  await sendApi(loginB.access_token, room.id, bufferedText);
  const log = page.getByRole('log', { name: '消息列表' });
  await log.getByText(initialText, { exact: true }).waitFor({ timeout: 15000 });
  await log.getByText(bufferedText, { exact: true }).waitFor({ timeout: 15000 });
  assert.deepEqual(errors, []);
});
