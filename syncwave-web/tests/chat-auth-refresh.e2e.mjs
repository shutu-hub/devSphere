import test from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { appEnv, launchApp, registerUi, uniqueSuffix } from './chat-helpers.mjs';

const distro = process.env.SYNCWAVE_WSL_DISTRO ?? 'Ubuntu-22.04';
const fixturePath = fileURLToPath(new URL('../../syncwave-rust/tests/fixture/identity_session_fixture.sh', import.meta.url))
  .replace(/^([A-Za-z]):\\/, (_, drive) => `/mnt/${drive.toLowerCase()}/`)
  .replaceAll('\\', '/');

function sessionFixture(mode, username) {
  return execFileSync('wsl', ['-d', distro, '--exec', 'bash', fixturePath, mode, username], { encoding: 'utf8' }).trim();
}

function sessionState(username) {
  const [users, active, maxGeneration, previousSet, revoked] = sessionFixture('state', username).split('|').map(Number);
  return { users, active, maxGeneration, previousSet, revoked };
}

test('real Main chat requests share one refresh on concurrent 401 and retry once', { timeout: 120000 }, async t => {
  const username = `refresh_${uniqueSuffix()}`;
  const password = 'concurrent refresh password 123';
  const app = await launchApp(appEnv());
  t.after(async () => { await app.close().catch(() => {}); });
  const page = await app.firstWindow();
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  page.on('console', message => { if (message.type() === 'error') errors.push(message.text()); });
  await registerUi(page, username, password);
  await page.waitForTimeout(1000);
  assert.equal(sessionState(username).maxGeneration, 0);
  assert.equal(sessionFixture('expire-access', username), 'expired=1');
  const results = await page.evaluate(async () => {
    const request = { method: 'GET', path: '/v1/sync', query: { limit: '50' } };
    return Promise.all([window.syncwave.chat.request(request), window.syncwave.chat.request(request)]);
  });
  for (const result of results) {
    assert.equal(result.ok, true);
    if (result.ok) assert.equal(result.status, 200);
  }
  const after = sessionState(username);
  assert.equal(after.active, 1);
  assert.equal(after.maxGeneration, 1);
  assert.equal(after.previousSet, 1);
  assert.equal(after.revoked, 0);
  assert.equal(JSON.stringify(results).includes('access_token'), false);
  assert.deepEqual(errors, []);
});

test('revoked session: concurrent chat requests fail refresh and return to login', { timeout: 120000 }, async t => {
  const username = `revoked_${uniqueSuffix()}`;
  const password = 'revoked refresh password 123';
  const app = await launchApp(appEnv());
  t.after(async () => { await app.close().catch(() => {}); });
  const page = await app.firstWindow();
  await registerUi(page, username, password);
  await page.waitForTimeout(1000);
  await page.evaluate(() => {
    window.__authExpiredCount = 0;
    window.syncwave.auth.onExpired(() => { window.__authExpiredCount += 1; });
  });
  assert.equal(sessionFixture('expire-access', username), 'expired=1');
  assert.equal(sessionFixture('revoke', username), 'revoked=1');
  const results = await page.evaluate(async () => {
    const request = { method: 'GET', path: '/v1/sync', query: { limit: '50' } };
    return Promise.all([window.syncwave.chat.request(request), window.syncwave.chat.request(request)]);
  });
  for (const result of results) {
    assert.equal(result.ok, false);
    assert.ok(result.error && typeof result.error.code === 'string');
  }
  assert.ok(results.some(result => result.error.code === 'invalid_refresh_token'));
  assert.equal(JSON.stringify(results).includes('access_token'), false);
  await page.getByRole('heading', { name: '登录' }).waitFor({ timeout: 20000 });
  assert.ok(await page.evaluate(() => window.__authExpiredCount) >= 1);
  const me = await page.evaluate(() => window.syncwave.auth.me());
  assert.equal(me.ok, true);
  assert.equal(me.authenticated, false);
  const after = sessionState(username);
  assert.equal(after.active, 0);
  assert.equal(after.revoked, 1);
});
