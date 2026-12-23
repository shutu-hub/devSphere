import test from 'node:test';
import assert from 'node:assert/strict';
import {
  appEnv, createGroup, launchApp, loginApi, loginUi, makeFriends, registerApi, sendApi, services, uniqueSuffix,
} from './chat-helpers.mjs';
import { startRealtimeProxy } from './chat-realtime-proxy.mjs';

test('real two-room after_change recovery stays within the room and page budgets', { timeout: 90000 }, async t => {
  const suffix = uniqueSuffix();
  const userA = `tworoom_${suffix}`;
  const userB = `tworomb_${suffix}`;
  const password = 'two room recovery password 123';
  const groupA = `TwoRoomA ${suffix}`;
  const groupB = `TwoRoomB ${suffix}`;
  const initialA = `two initial a ${suffix}`;
  const initialB = `two initial b ${suffix}`;
  const missedA = `two missed a ${suffix}`;
  const missedB = `two missed b ${suffix}`;
  await registerApi(userA, password);
  const b = await registerApi(userB, password);
  const loginA = await loginApi(userA, password);
  const loginB = await loginApi(userB, password);
  await makeFriends(loginA.access_token, loginB.access_token, b.user.id);
  const roomA = await createGroup(loginA.access_token, groupA, [b.user.id]);
  const roomB = await createGroup(loginA.access_token, groupB, [b.user.id]);
  await sendApi(loginA.access_token, roomA.id, initialA);
  await sendApi(loginA.access_token, roomB.id, initialB);
  const proxy = await startRealtimeProxy({ upstream: services.realtime });
  const app = await launchApp(appEnv({ SYNCWAVE_REALTIME_ENDPOINT: proxy.url }));
  t.after(async () => {
    proxy.setDropRooms([]);
    await app.close().catch(() => {});
    await proxy.close();
  });
  const page = await app.firstWindow();
  await page.clock.install({ time: new Date() });
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  page.on('console', message => { if (message.type() === 'error') errors.push(message.text()); });
  await loginUi(page, userA, password);
  const roomButtonA = page.getByRole('button', { name: new RegExp(groupA) });
  const roomButtonB = page.getByRole('button', { name: new RegExp(groupB) });
  await roomButtonA.waitFor({ timeout: 20000 });
  await roomButtonB.waitFor({ timeout: 20000 });
  const deadline = Date.now() + 15000;
  while (Date.now() < deadline) {
    const state = await page.evaluate(() => window.syncwave.chat.realtime.connect());
    if (state.state === 'open' && proxy.wsOpenedAt) break;
    await page.waitForTimeout(200);
  }
  assert.ok(proxy.wsOpenedAt);
  await roomButtonA.click();
  await page.getByRole('log', { name: '消息列表' }).getByText(initialA, { exact: true }).waitFor({ timeout: 20000 });
  await roomButtonB.click();
  await page.getByRole('log', { name: '消息列表' }).getByText(initialB, { exact: true }).waitFor({ timeout: 20000 });
  await roomButtonA.click();
  await page.getByRole('log', { name: '消息列表' }).getByText(initialA, { exact: true }).waitFor({ timeout: 20000 });

  proxy.setDropRooms([roomA.id, roomB.id]);
  await sendApi(loginB.access_token, roomA.id, missedA);
  await sendApi(loginB.access_token, roomB.id, missedB);
  await page.waitForTimeout(800);
  assert.equal(await page.getByText(missedA, { exact: true }).count(), 0);
  const before = proxy.syncRequests.length;
  await page.clock.runFor(37000);
  await page.waitForTimeout(1000);
  assert.ok(proxy.syncRequests.length > before, 'calibration did not run');
  await page.getByRole('log', { name: '消息列表' }).getByText(missedA, { exact: true }).waitFor({ timeout: 15000 });
  await roomButtonB.click();
  await page.getByRole('log', { name: '消息列表' }).getByText(missedB, { exact: true }).waitFor({ timeout: 15000 });
  await page.screenshot({ path: 'test-results/chat-two-room-recovery.png' });
  assert.deepEqual(errors, []);
});
