import assert from 'node:assert/strict';
import { readFile, writeFile } from 'node:fs/promises';
import path from 'node:path';
import test from 'node:test';
import { _electron as electron } from 'playwright';

async function readyFile(exchange) {
  const until = Date.now() + 150_000;
  while (Date.now() < until) {
    try {
      return JSON.parse(await readFile(path.join(exchange, 'desktop-ready.json'), 'utf8'));
    } catch (error) {
      if (error.code !== 'ENOENT') throw error;
      await new Promise(resolve => setTimeout(resolve, 100));
    }
  }
  throw new Error('Isolated Rust RTC fixture did not become ready');
}

test('packaged Windows desktop receives real RTC calls and compensates for missing realtime delivery', { timeout: 240_000 }, async t => {
  const exchange = process.env.SYNCWAVE_RTC_DESKTOP_EXCHANGE;
  const executablePath = process.env.SYNCWAVE_TEST_EXECUTABLE;
  assert.ok(exchange && executablePath, 'The isolated Rust fixture and current Windows package are required');
  const fixture = await readyFile(exchange);
  const endpoints = JSON.parse(await readFile(path.join(exchange, 'desktop-host-endpoints.json'), 'utf8'));
  const env = { ...process.env,
    SYNCWAVE_IDENTITY_ENDPOINT: endpoints.identity,
    SYNCWAVE_COLLABORATION_ENDPOINT: endpoints.collaboration,
    SYNCWAVE_REALTIME_ENDPOINT: endpoints.realtime,
  };
  delete env.ELECTRON_RUN_AS_NODE;
  delete env.SYNCWAVE_DEV_URL;
  const app = await electron.launch({ executablePath, args: [`--user-data-dir=${path.join(exchange, 'profile')}`], env, timeout: 30000 });
  t.after(() => app.close().catch(() => {}));
  const page = await app.firstWindow();
  async function login(username) {
    await page.getByLabel('用户名', { exact: true }).fill(username);
    await page.getByLabel('密码', { exact: true }).fill('RTC lease integration fixture password');
    await page.getByRole('button', { name: '登录', exact: true }).click();
    await page.getByRole('navigation', { name: '主导航' }).waitFor();
  }
  await login(fixture.username);
  const opened = await page.evaluate(async () => {
    window.rtcEvidenceFrames = [];
    window.syncwave.chat.realtime.onFrame(event => {
      const frame = JSON.parse(event.frame);
      if (frame.type === 'call.changed') window.rtcEvidenceFrames.push(frame.data);
    });
    return (await window.syncwave.chat.realtime.connect()).state;
  });
  assert.equal(opened, 'open');
  await writeFile(path.join(exchange, 'desktop-authenticated'), 'ready');

  const ringing = page.getByRole('status', { name: '语音来电', exact: true });
  await ringing.waitFor({ timeout: 12000 });
  await page.waitForFunction(() => window.rtcEvidenceFrames.some(view => view.media_kind === 'audio' && view.my_seat.state === 'invited'));
  const decline = page.getByRole('group', { name: '来电操作' }).getByRole('button', { name: '拒绝', exact: true });
  assert.ok((await decline.boundingBox())?.height >= 44);
  await decline.focus();
  await decline.press('Enter');
  await ringing.waitFor({ state: 'hidden' });
  assert.equal(await page.evaluate(() => document.activeElement?.closest('nav')?.getAttribute('aria-label')), '主导航');
  await writeFile(path.join(exchange, 'desktop-realtime-declined'), 'done');

  const missedPush = page.getByRole('status', { name: '视频来电', exact: true });
  await missedPush.waitFor({ timeout: 12000 });
  assert.equal(await page.evaluate(() => window.rtcEvidenceFrames.some(view => view.media_kind === 'video')), false);
  await decline.click();
  await missedPush.waitFor({ state: 'hidden' });
  await writeFile(path.join(exchange, 'desktop-snapshot-declined'), 'done');
  await ringing.waitFor({ timeout: 12000 });
  await page.getByRole('button', { name: '设置', exact: true }).click();
  await page.getByRole('button', { name: '退出登录', exact: true }).click();
  await page.getByRole('heading', { name: '登录', exact: true }).waitFor();
  assert.equal(await ringing.count(), 0);
  const unsigned = await page.evaluate(() => window.syncwave.chat.request({ method: 'GET', path: '/v1/calls/active' }));
  assert.equal(unsigned.error?.status, 401);
  await login(fixture.outsider_username);
  const newAccount = await page.evaluate(() => window.syncwave.chat.request({ method: 'GET', path: '/v1/calls/active' }));
  assert.deepEqual(newAccount.data?.items, []);
  assert.equal(await ringing.count(), 0);
  await writeFile(path.join(exchange, 'desktop-account-switched'), 'done');
  console.log('rtc_packaged_desktop=real_ws,keyboard_decline,real_snapshot_without_router,account_switch');
});
