import test from 'node:test';
import assert from 'node:assert/strict';
import { _electron as electron } from 'playwright';

// Requires the three real S1 Rust services on 127.0.0.1:17001/17002/17003.
// This intentionally differs from electron.e2e.mjs's controlled HTTP fixture.
test('real Electron IPC reads real Rust health state', { timeout: 60000 }, async t => {
  const env = { ...process.env };
  delete env.ELECTRON_RUN_AS_NODE;
  delete env.SYNCWAVE_DEV_URL;
  for (const id of ['identity', 'collaboration', 'realtime']) {
    delete env[`SYNCWAVE_${id.toUpperCase()}_ENDPOINT`];
  }
  const executablePath = env.SYNCWAVE_TEST_EXECUTABLE ?? env.SYNCWAVE_ELECTRON_BINARY;
  const app = await electron.launch({
    ...(executablePath ? { executablePath, args: [] } : { args: ['.'] }),
    cwd: process.cwd(), env, timeout: 30000,
  });
  t.after(async () => { await app.close().catch(() => {}); });
  const page = await app.firstWindow();
  const suffix = Date.now().toString(36).slice(-10);
  const username = `e2e_${suffix}`;
  await page.getByRole('heading', { name: '登录' }).waitFor();
  await page.getByRole('button', { name: '去注册', exact: true }).click();
  await page.getByRole('heading', { name: '注册' }).waitFor();
  await page.getByLabel('用户名').fill(username);
  await page.getByLabel('密码').fill('real e2e password 123');
  await page.getByRole('button', { name: '注册', exact: true }).click();
  await page.getByRole('heading', { name: '消息' }).waitFor();
  await page.getByRole('button', { name: '设置', exact: true }).click();
  await page.getByRole('dialog').waitFor();

  const services = [
    ['identity', '身份服务', 'PostgreSQL：正常'],
    ['collaboration', '协作服务', 'NATS：正常'],
    ['realtime', '实时服务', 'Redis：正常'],
  ];
  for (const [id, title, expectedText] of services) {
    const card = page.locator(`[data-service="${id}"]`);
    assert.equal(await card.getAttribute('data-state'), 'idle');
    await page.getByRole('button', { name: `检查${title}` }).click();
    await page.waitForFunction(serviceId => {
      return document.querySelector(`[data-service="${serviceId}"]`)?.dataset.state === 'ok';
    }, id, { timeout: 5000 });
    const text = await card.textContent();
    assert.match(text ?? '', new RegExp(expectedText));
    if (id === 'identity') assert.match(text ?? '', /PostgreSQL：正常/);
    if (id === 'collaboration') assert.match(text ?? '', /PostgreSQL：正常/);
    if (id === 'realtime') assert.match(text ?? '', /NATS：正常/);
  }
});
