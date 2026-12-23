import test from 'node:test';
import assert from 'node:assert/strict';
import {
  appEnv, createGroup, launchApp, loginApi, loginUi, makeFriends, registerApi, sendApi, services, uniqueSuffix,
} from './chat-helpers.mjs';
import { chatFaultService } from './chat-fault-service.mjs';

const gateway = chatFaultService({ role: 'gateway-b', endpoint: services.realtimeB,
  container: process.env.SYNCWAVE_REALTIME_B_CONTAINER ?? 'syncwave-s1-realtime-b-app' });

test('real Gateway B outage: reconnect restores the missed room message and directory', { timeout: 180000 }, async t => {
  const suffix = uniqueSuffix();
  const userA = `recona_${suffix}`;
  const userB = `reconb_${suffix}`;
  const password = 'reconnect chat password 123';
  const group = `Reconnect ${suffix}`;
  const offlineGroup = `Offline ${suffix}`;
  await registerApi(userA, password);
  const b = await registerApi(userB, password);
  const loginA = await loginApi(userA, password);
  const loginB = await loginApi(userB, password);
  await makeFriends(loginA.access_token, loginB.access_token, b.user.id);
  const room = await createGroup(loginA.access_token, group, [b.user.id]);
  await sendApi(loginA.access_token, room.id, 'initial message');
  const appA = await launchApp(appEnv());
  const appB = await launchApp(appEnv({ SYNCWAVE_REALTIME_ENDPOINT: services.realtimeB }));
  t.after(async () => { await Promise.all([appA.close().catch(() => {}), appB.close().catch(() => {})]); });
  let gatewayStopped = false;
  t.after(async () => {
    if (gatewayStopped) {
      await gateway.start();
    }
  });
  const pageA = await appA.firstWindow();
  const pageB = await appB.firstWindow();
  const errors = [];
  for (const [name, page] of [['A', pageA], ['B', pageB]]) {
    page.on('pageerror', error => errors.push(`${name}: ${error.message}`));
    page.on('console', message => { if (message.type() === 'error') errors.push(`${name}: ${message.text()}`); });
  }
  await loginUi(pageA, userA, password);
  await loginUi(pageB, userB, password);
  await pageA.getByRole('button', { name: new RegExp(group) }).click();
  await pageB.getByRole('button', { name: new RegExp(group) }).click();
  await pageA.getByRole('heading', { name: group, exact: true }).waitFor({ timeout: 20000 });
  await pageB.getByRole('heading', { name: group, exact: true }).waitFor({ timeout: 20000 });
  await pageB.getByRole('log', { name: '消息列表' }).getByText('initial message', { exact: true }).waitFor({ timeout: 20000 });
  await pageB.getByText('连接中…', { exact: true }).waitFor({ state: 'detached', timeout: 10000 });
  await pageB.waitForFunction(async () => (await window.syncwave.chat.realtime.connect()).state === 'open', null, { timeout: 15000 });
  await pageB.evaluate(() => {
    window.__gatewayReopened = false;
    window.syncwave.chat.realtime.onFrame(event => {
      if (JSON.parse(event.frame).type === 'connection.ready') window.__gatewayReopened = true;
    });
  });

  gatewayStopped = true;
  await gateway.stop();
  await pageB.getByText('重连中…', { exact: true }).waitFor({ timeout: 20000 });
  await createGroup(loginA.access_token, offlineGroup, [b.user.id]);
  await pageA.getByLabel('输入消息').fill('missed while offline');
  await pageA.getByRole('button', { name: '发送', exact: true }).click();
  const logA = pageA.getByRole('log', { name: '消息列表' });
  await logA.getByText('missed while offline', { exact: true }).waitFor({ timeout: 20000 });
  await pageB.waitForTimeout(1000);
  assert.equal((await pageB.getByRole('log', { name: '消息列表' }).innerText()).includes('missed while offline'), false);

  await gateway.start();
  gatewayStopped = false;
  const logB = pageB.getByRole('log', { name: '消息列表' });
  try {
    await logB.getByText('missed while offline', { exact: true }).waitFor({ timeout: 60000 });
  } catch (error) {
    console.error('B connection after restart:', JSON.stringify(await pageB.locator('section > header [aria-live]').innerText()));
    console.error('B body tail:', JSON.stringify((await pageB.locator('body').innerText()).slice(-1000)));
    console.error('page errors:', JSON.stringify(errors));
    throw error;
  }
  await pageB.getByText(offlineGroup, { exact: true }).first().waitFor({ timeout: 30000 });
  await pageB.waitForFunction(() => window.__gatewayReopened, null, { timeout: 35000 });
  await pageA.getByLabel('输入消息').fill('after reconnect');
  await pageA.getByRole('button', { name: '发送', exact: true }).click();
  await logB.getByText('after reconnect', { exact: true }).waitFor({ timeout: 20000 });
  await pageB.screenshot({ path: 'test-results/chat-reconnect.png' });
  assert.deepEqual(errors, []);
});
