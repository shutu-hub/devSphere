import test from 'node:test';
import assert from 'node:assert/strict';
import {
  appEnv, launchApp, loginApi, loginUi, makeFriends, registerApi, sendApi, services, uniqueSuffix,
  waitForPersisted,
} from './chat-helpers.mjs';
import { startCollaborationProxy } from './chat-collaboration-proxy.mjs';
import { openGatewaySocket, waitForGatewayFrame } from './chat-wire-fixture.mjs';
import { createFixtureGroup } from './chat-candidate-fixture.mjs';

test('real account switch clears previous chat data and reloads the new account state', { timeout: 120000 }, async t => {
  const suffix = uniqueSuffix();
  const userA = `switcha_${suffix}`;
  const userB = `switchb_${suffix}`;
  const userC = `switchc_${suffix}`;
  const password = 'account switch password 123';
  const groupName = `OnlyA ${suffix}`;
  await registerApi(userA, password);
  await registerApi(userB, password);
  const c = await registerApi(userC, password);
  const loginA = await loginApi(userA, password);
  const loginC = await loginApi(userC, password);
  await makeFriends(loginA.access_token, loginC.access_token, c.user.id);
  const group = await createFixtureGroup(loginA.access_token, groupName, [c.user.id]);
  const heldText = `Earlier account history ${suffix}`;
  const seeded = await sendApi(loginC.access_token, group.id, heldText);
  await waitForPersisted(loginC.access_token, group.id, seeded.client_msg_id);
  const proxy = await startCollaborationProxy({ upstream: services.collaboration });
  t.after(() => proxy.close());
  const app = await launchApp(appEnv({ SYNCWAVE_COLLABORATION_ENDPOINT: proxy.url }));
  t.after(async () => { await app.close().catch(() => {}); });
  const page = await app.firstWindow();
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  page.on('console', message => { if (message.type() === 'error') errors.push(message.text()); });
  await loginUi(page, userA, password);
  const groupButton = page.locator(`[data-room-id="${group.id}"]`);
  await groupButton.waitFor({ timeout: 20000 });
  const delayedHistory = proxy.gateMatchingResponse('GET', `/v1/rooms/${group.id}/messages`);
  t.after(() => delayedHistory.release());
  await groupButton.click();
  const held = await delayedHistory.observed;
  assert.equal(held.status, 200);
  assert.ok(held.body.includes(heldText));
  await page.getByRole('button', { name: '设置', exact: true }).click();
  const settings = page.getByRole('dialog');
  await settings.waitFor();
  await settings.getByRole('button', { name: '退出登录', exact: true }).click();
  await page.getByRole('heading', { name: '登录' }).waitFor();
  await loginUi(page, userB, password);
  await page.getByText('暂无会话', { exact: true }).waitFor({ timeout: 20000 });
  await page.waitForFunction(async () => (await window.syncwave.chat.realtime.connect()).state === 'open');
  await page.evaluate(roomId => {
    window.previousAccountFrames = [];
    window.syncwave.chat.realtime.onFrame(event => {
      const frame = JSON.parse(event.frame);
      if (frame.data?.room_id === roomId) window.previousAccountFrames.push(frame.type);
    });
  }, group.id);
  delayedHistory.release();
  const laterText = `Earlier account live message ${suffix}`;
  const memberSocket = await openGatewaySocket(services.realtime, loginC.access_token);
  t.after(() => memberSocket.close());
  const delivered = waitForGatewayFrame(memberSocket, frame => frame.type === 'message.created' &&
    frame.data.room_id === group.id && frame.data.content === laterText);
  const later = await sendApi(loginC.access_token, group.id, laterText);
  const [persisted, live] = await Promise.all([
    waitForPersisted(loginC.access_token, group.id, later.client_msg_id), delivered,
  ]);
  assert.equal(live.frame.data.message_id, persisted.message_id);
  assert.equal(await page.getByText(groupName, { exact: true }).count(), 0);
  assert.equal(await page.getByText(heldText, { exact: true }).count(), 0);
  assert.equal(await page.getByText(laterText, { exact: true }).count(), 0);
  assert.deepEqual(await page.evaluate(() => window.previousAccountFrames), []);
  await page.getByRole('button', { name: '设置', exact: true }).click();
  await page.getByRole('dialog').getByRole('button', { name: '退出登录', exact: true }).click();
  await page.getByRole('heading', { name: '登录' }).waitFor();
  await loginUi(page, userA, password);
  await groupButton.click();
  const history = page.getByRole('log', { name: '消息列表' });
  await history.getByText(heldText, { exact: true }).waitFor();
  await history.getByText(laterText, { exact: true }).waitFor();
  console.log(JSON.stringify({ oldHistoryHeldUntilSwitch: true, previousAccountFramesSeen: 0, historyRestoredForOwner: true }));
  assert.deepEqual(errors, []);
});
