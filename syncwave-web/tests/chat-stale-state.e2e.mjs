import test from 'node:test';
import assert from 'node:assert/strict';
import {
  appEnv, createGroup, launchApp, loginApi, loginUi, makeFriends, registerApi, services, uniqueSuffix,
} from './chat-helpers.mjs';
import { startRealtimeProxy } from './chat-realtime-proxy.mjs';
import { contrast } from './contrast.mjs';

test('real stale state appears after 90s of failed calibration and clears on success', { timeout: 90000 }, async t => {
  const suffix = uniqueSuffix();
  const userA = `stalea_${suffix}`;
  const userB = `staleb_${suffix}`;
  const password = 'stale state password 123';
  const groupName = `Stale ${suffix}`;
  await registerApi(userA, password);
  const b = await registerApi(userB, password);
  const loginA = await loginApi(userA, password);
  const loginB = await loginApi(userB, password);
  await makeFriends(loginA.access_token, loginB.access_token, b.user.id);
  await createGroup(loginA.access_token, groupName, [b.user.id]);
  const proxy = await startRealtimeProxy({ upstream: services.realtime });
  const app = await launchApp(appEnv({ SYNCWAVE_REALTIME_ENDPOINT: proxy.url }));
  t.after(async () => {
    await app.close().catch(() => {});
    await proxy.close();
  });
  const page = await app.firstWindow();
  await page.clock.install({ time: new Date() });
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  page.on('console', message => { if (message.type() === 'error') errors.push(message.text()); });
  await loginUi(page, userA, password);
  await page.getByRole('button', { name: new RegExp(groupName) }).click();
  await page.getByRole('region', { name: '与群聊的会话' }).getByText('还没有消息', { exact: true }).waitFor({ timeout: 20000 });
  await contrast(page, 'state-empty');
  await page.screenshot({ path: 'test-results/chat-state-empty.png' });
  const deadline = Date.now() + 15000;
  while (Date.now() < deadline) {
    const state = await page.evaluate(() => window.syncwave.chat.realtime.connect());
    if (state.state === 'open' && proxy.wsOpenedAt) break;
    await page.waitForTimeout(200);
  }
  assert.ok(proxy.wsOpenedAt);
  let previousCount = -1;
  for (let quiet = 0; quiet < 8; quiet += 1) {
    await page.waitForTimeout(250);
    if (proxy.syncRequests.length === previousCount) break;
    previousCount = proxy.syncRequests.length;
  }
  proxy.setBlockSync(true);
  for (let tick = 0; tick < 4; tick += 1) {
    const before = proxy.syncRequests.length;
    await page.clock.runFor(37000);
    await page.waitForTimeout(500);
    assert.ok(proxy.syncRequests.length > before, `calibration ${tick + 1} did not attempt /v1/sync`);
    assert.equal(proxy.syncRequests.at(-1).status, 503);
  }
  const stale = page.getByText('正在同步…', { exact: true });
  await stale.waitFor({ timeout: 10000 });
  await page.locator('[aria-live="polite"]').filter({ hasText: '正在同步…' }).waitFor();
  await contrast(page, 'state-stale');
  await page.screenshot({ path: 'test-results/chat-stale.png' });
  proxy.setBlockSync(false);
  await page.clock.runFor(37000);
  await page.waitForTimeout(800);
  await stale.waitFor({ state: 'detached', timeout: 10000 });
  assert.deepEqual(errors, []);
});
