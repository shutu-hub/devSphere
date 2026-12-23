import test from 'node:test';
import assert from 'node:assert/strict';
import {
  appEnv, createGroup, launchApp, loginApi, loginUi, makeFriends, registerApi, sendApi, services, uniqueSuffix,
} from './chat-helpers.mjs';
import { startRealtimeProxy } from './chat-realtime-proxy.mjs';
import { syncFixtureSql as sql } from './chat-sync-fixture.mjs';

test('real WS delivers without per-event sync, and a dropped tail recovers through room reset', { timeout: 150000 }, async t => {
  const suffix = uniqueSuffix();
  const userA = `recova_${suffix}`;
  const userB = `recovb_${suffix}`;
  const password = 'sync recovery password 123';
  const groupName = `Recovery ${suffix}`;
  const normalText = `normal ws ${suffix}`;
  const droppedTexts = [1, 2, 3].map(index => `dropped ${index} ${suffix}`);
  const afterResetText = `after reset ${suffix}`;
  await registerApi(userA, password);
  const b = await registerApi(userB, password);
  const loginA = await loginApi(userA, password);
  const loginB = await loginApi(userB, password);
  await makeFriends(loginA.access_token, loginB.access_token, b.user.id);
  const room = await createGroup(loginA.access_token, groupName, [b.user.id]);
  assert.match(room.id, /^[1-9]\d{0,18}$/);
  const proxy = await startRealtimeProxy({ upstream: services.realtime });
  const app = await launchApp(appEnv({ SYNCWAVE_REALTIME_ENDPOINT: proxy.url }));
  t.after(async () => {
    proxy.setDropRoom(null);
    await app.close().catch(() => {});
    await proxy.close();
  });
  const page = await app.firstWindow();
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  page.on('console', message => { if (message.type() === 'error') errors.push(message.text()); });
  await loginUi(page, userA, password);
  await page.getByRole('button', { name: new RegExp(groupName) }).click();
  const log = page.getByRole('log', { name: '消息列表' });
  await page.getByRole('region', { name: '与群聊的会话' }).getByText('还没有消息', { exact: true }).waitFor({ timeout: 20000 });
  const deadline = Date.now() + 15000;
  while (Date.now() < deadline) {
    const state = await page.evaluate(() => window.syncwave.chat.realtime.connect());
    if (state.state === 'open' && proxy.wsOpenedAt) break;
    await page.waitForTimeout(200);
  }
  assert.ok(proxy.wsOpenedAt, 'proxy websocket did not open');
  let previousCount = -1;
  for (let quiet = 0; quiet < 8; quiet += 1) {
    await page.waitForTimeout(250);
    if (proxy.syncRequests.length === previousCount) break;
    previousCount = proxy.syncRequests.length;
  }
  assert.ok(proxy.syncRequests.length > 0);
  const lastSyncBeforeNormal = proxy.syncRequests.at(-1);

  const beforeNormal = proxy.syncRequests.length;
  await sendApi(loginB.access_token, room.id, normalText);
  await log.getByText(normalText, { exact: true }).waitFor({ timeout: 15000 });
  await page.waitForTimeout(1500);
  assert.equal(proxy.syncRequests.length, beforeNormal, 'normal WS message triggered /v1/sync');

  proxy.setDropRoom(room.id);
  for (const text of droppedTexts) await sendApi(loginB.access_token, room.id, text);
  await page.waitForTimeout(800);
  for (const text of droppedTexts) {
    assert.equal(await log.getByText(text, { exact: true }).count(), 0);
  }
  const maxChange = Number(sql(`SELECT MAX(change_seq) FROM room_events WHERE room_id = '${room.id}'`));
  assert.ok(maxChange >= 4);
  sql(`DELETE FROM room_events WHERE room_id = '${room.id}' AND change_seq < ${maxChange}`);
  const beforeCalibration = proxy.syncRequests.length;
  const trimAt = Date.now();

  for (const text of droppedTexts) {
    await log.getByText(text, { exact: true }).waitFor({ timeout: 50000 });
  }
  const newSyncs = proxy.syncRequests.slice(beforeCalibration);
  assert.ok(newSyncs.length > 0, 'recovery did not run through calibration');
  const observedMs = newSyncs[0].at - trimAt;
  const sinceLastSyncMs = newSyncs[0].at - (lastSyncBeforeNormal?.at ?? trimAt);
  assert.ok(observedMs < 50000);
  console.log(JSON.stringify({
    calibration_wait_after_trim_ms: observedMs,
    calibration_wait_since_last_sync_ms: sinceLastSyncMs,
    sync_requests_before_trim: beforeCalibration,
  }));
  await log.getByText(normalText, { exact: true }).waitFor();
  assert.equal(await page.getByRole('alert').count(), 0);

  proxy.setDropRoom(null);
  await sendApi(loginB.access_token, room.id, afterResetText);
  await log.getByText(afterResetText, { exact: true }).waitFor({ timeout: 15000 });
  await page.screenshot({ path: 'test-results/chat-sync-recovery.png' });
  assert.deepEqual(errors, []);
});
