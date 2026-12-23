import test from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { _electron as electron } from 'playwright';

// Requires the real packaged app and the real Identity service/PostgreSQL/Redis.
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

function launchEnv() {
  const env = { ...process.env };
  delete env.ELECTRON_RUN_AS_NODE;
  delete env.SYNCWAVE_DEV_URL;
  for (const id of ['identity', 'collaboration', 'realtime']) {
    delete env[`SYNCWAVE_${id.toUpperCase()}_ENDPOINT`];
  }
  return env;
}

function launchOptions() {
  const executablePath = process.env.SYNCWAVE_TEST_EXECUTABLE ?? process.env.SYNCWAVE_ELECTRON_BINARY;
  return { ...(executablePath ? { executablePath, args: [] } : { args: ['.'] }), cwd: process.cwd(), env: launchEnv(), timeout: 30000 };
}

test('real Electron auth page uses real Identity, refreshes after access expiry and logs out', { timeout: 120000 }, async t => {
  const app = await electron.launch(launchOptions());
  t.after(async () => { await app.close().catch(() => {}); });
  const page = await app.firstWindow();
  const username = `auth_${Date.now().toString(36).slice(-9)}`;
  const password = 'real auth password 123';

  await page.getByRole('heading', { name: '登录' }).waitFor();
  await page.getByRole('button', { name: '去注册', exact: true }).click();
  await page.getByRole('heading', { name: '注册' }).waitFor();
  await page.getByLabel('用户名').fill(username);
  await page.getByLabel('密码').fill(password);
  await page.getByRole('button', { name: '注册', exact: true }).click();
  await page.getByRole('heading', { name: '消息' }).waitFor();

  const bridge = await page.evaluate(async () => {
    const state = await window.syncwave.auth.me();
    return {
      state,
      keys: Object.keys(window.syncwave.auth).sort(),
      local: Object.keys(window.localStorage),
      session: Object.keys(window.sessionStorage),
      leakedInDom: document.documentElement.innerHTML.includes('access_token') || document.documentElement.innerHTML.includes('refresh_token'),
    };
  });
  assert.equal(bridge.state.authenticated, true);
  assert.equal(bridge.state.user.username, username);
  assert.match(bridge.state.user.id, /^[1-9][0-9]{0,18}$/);
  assert.ok(BigInt(bridge.state.user.id) > 9007199254740991n, 'real Snowflake ID must exceed Number.MAX_SAFE_INTEGER');
  assert.deepEqual(bridge.keys, ['login', 'logout', 'me', 'onExpired', 'register']);
  assert.deepEqual(bridge.local, []);
  assert.deepEqual(bridge.session, []);
  assert.equal(JSON.stringify(bridge.state).includes('access_token'), false);
  assert.equal(JSON.stringify(bridge.state).includes('refresh_token'), false);
  assert.equal(bridge.leakedInDom, false);

  const before = sessionState(username);
  assert.equal(before.users, 1);
  assert.equal(before.active, 1);
  assert.equal(before.maxGeneration, 0);
  assert.equal(before.previousSet, 0);
  assert.equal(sessionFixture('expire-access', username), 'expired=1');

  // Reload only the renderer. Main keeps the in-memory session, observes the
  // expired access token, performs exactly one real refresh, and restores me.
  await page.reload();
  await page.getByRole('heading', { name: '消息' }).waitFor();
  const afterRefresh = sessionState(username);
  assert.equal(afterRefresh.active, 1);
  assert.equal(afterRefresh.maxGeneration, 1);
  assert.equal(afterRefresh.previousSet, 1);
  assert.equal(afterRefresh.revoked, 0);

  await page.getByRole('button', { name: '设置', exact: true }).click();
  await page.getByRole('dialog').waitFor();
  await page.getByText(`@${username}`).waitFor();
  await page.getByRole('button', { name: '退出登录', exact: true }).click();
  await page.getByRole('heading', { name: '登录' }).waitFor();

  const afterLogout = await page.evaluate(async () => window.syncwave.auth.me());
  assert.equal(afterLogout.ok, true);
  assert.equal(afterLogout.authenticated, false);
  const finalState = sessionState(username);
  assert.equal(finalState.active, 0);
  assert.equal(finalState.revoked, 1);

  await page.getByLabel('用户名').fill(username);
  await page.getByLabel('密码').fill('definitely wrong password');
  await page.getByRole('button', { name: '登录', exact: true }).click();
  await page.getByText('用户名或密码不正确。').waitFor();
  assert.equal(await page.getByRole('heading', { name: '登录' }).isVisible(), true);
});

test('real Electron auth page shows an error when the real Identity service is unavailable', { timeout: 90000 }, async t => {
  const container = process.env.SYNCWAVE_IDENTITY_CONTAINER ?? 'syncwave-s1-identity-app';
  const docker = (...args) => execFileSync('wsl', ['-d', distro, '--exec', 'docker', ...args], { encoding: 'utf8' });
  docker('stop', container);
  t.after(() => {
    try { docker('start', container); } catch { /* the evidence step reports the restart state */ }
  });
  const app = await electron.launch(launchOptions());
  t.after(async () => { await app.close().catch(() => {}); });
  const page = await app.firstWindow();
  await page.getByRole('heading', { name: '登录' }).waitFor();
  await page.getByLabel('用户名').fill('unavailable_user');
  await page.getByLabel('密码').fill('unavailable password 123');
  await page.getByRole('button', { name: '登录', exact: true }).click();
  await page.getByText('无法连接身份服务，请确认后端已启动。').waitFor();
  assert.equal(await page.getByRole('heading', { name: '登录' }).isVisible(), true);
});
