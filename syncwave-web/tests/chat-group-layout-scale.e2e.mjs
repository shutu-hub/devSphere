import test from 'node:test';
import assert from 'node:assert/strict';
import { appendFile, mkdir, writeFile } from 'node:fs/promises';
import path from 'node:path';
import {
  api, appEnv, bearer, createGroup, launchApp, loginUi,
  makeFriends, services, uniqueSuffix,
} from './chat-helpers.mjs';

// This is an intentionally heavy, opt-in scale test: it seeds a real 500-member
// group through the public Identity/Collaboration APIs (no SQL, no fake
// members) and then drives the real packaged Electron sidebar search. It is
// kept out of the default layout regression command because it creates 499
// live accounts and uses real Argon2 registration/login + 499 accept-friend
// flows.
test('real Electron 500-member group: real paginated loading, real member count, and search finds the last member', { timeout: 1500000 }, async t => {
  const suffix = uniqueSuffix();
  const password = 'scale member password 123';
  const memberTotal = 500;
  const invitedCount = memberTotal - 1;
  const ownerName = `scaleowner_${suffix}`;
  const ownerDisplay = `Scale Owner ${suffix}`;
  await mkdir('test-results', { recursive: true });
  const seedErrorLog = path.resolve('test-results', 'group-layout-scale-seed-errors.txt');
  await writeFile(seedErrorLog, '', 'utf8');
  const delay = ms => new Promise(resolve => setTimeout(resolve, ms));
  async function recordSeedError(entry) {
    await appendFile(seedErrorLog, `${JSON.stringify({ at: new Date().toISOString(), ...entry })}\n`, 'utf8');
  }
  // Only fixture seeding auth retries bounded transient 5xx/network failures.
  // Records non-secret request context for every retry (username is generated
  // test data; password/token/Authorization are never written).
  async function seedAuth(operation, username, extraBody = {}) {
    const endpoint = operation === 'register' ? '/v1/auth/register' : '/v1/auth/login';
    const body = operation === 'register'
      ? { username, password, ...extraBody }
      : { username, password };
    for (let attempt = 1; attempt <= 3; attempt++) {
      let response;
      try {
        response = await fetch(`${services.identity}${endpoint}`, {
          method: 'POST',
          headers: { 'content-type': 'application/json' },
          body: JSON.stringify(body),
        });
      } catch (caught) {
        await recordSeedError({
          operation, username, attempt, status: 0, network_error: String(caught?.message ?? caught),
        });
        if (attempt === 3) throw new Error(`identity ${endpoint} network failure after ${attempt} attempts`);
        await delay(500 * attempt);
        continue;
      }
      const payload = await response.json().catch(() => null);
      if (response.ok) return payload;
      const error = payload?.error;
      await recordSeedError({
        operation,
        username,
        attempt,
        status: response.status,
        code: error?.code ?? null,
        message: error?.message ?? null,
        request_id: error?.request_id ?? null,
      });
      if (operation === 'register' && response.status === 409 && attempt > 1) {
        // The previous 5xx may have committed the account without returning
        // it. Login recovery uses the same real auth API, never fabricates a
        // user; failure is left to surface as the original register error.
        try {
          const recovered = await seedAuth('login', username);
          return { user: recovered.user };
        } catch {
          // Fall through to the register failure for the exact response.
        }
      }
      if (response.status < 500 || response.status > 599 || attempt === 3) {
        throw new Error(`identity ${endpoint} ${response.status} ${JSON.stringify(payload)}`);
      }
      await delay(500 * attempt);
    }
    throw new Error('unreachable');
  }
  const seedRegister = (username, display) => seedAuth('register', username, { display_name: display });
  const seedLogin = username => seedAuth('login', username);
  const owner = await seedRegister(ownerName, ownerDisplay);
  let ownerLogin = await seedLogin(ownerName);

  const targets = new Array(invitedCount);
  // Access tokens live 15 minutes. Seed in bounded chunks and refresh the
  // owner token between chunks so the real API setup is not cut off by TTL.
  for (let start = 0; start < invitedCount; start += 100) {
    ownerLogin = await seedLogin(ownerName);
    const end = Math.min(start + 100, invitedCount);
    let next = start;
    async function seedWorker() {
      while (next < end) {
        const index = next++;
        const username = `sc${suffix}${index}`;
        const display = `Scale Member ${index} ${suffix}`;
        const user = await seedRegister(username, display);
        const login = await seedLogin(username);
        await makeFriends(ownerLogin.access_token, login.access_token, user.user.id);
        // `user` here is the register response `{ user: UserRow }`; keep the
        // actual user object so later `target.user.id` is the snowflake ID
        // (not undefined -> JSON null -> invalid member_ids).
        targets[index] = { user: user.user, display };
      }
    }
    await Promise.all(Array.from({ length: 3 }, () => seedWorker()));
  }
  assert.equal(targets.filter(Boolean).length, invitedCount);
  // Refresh the owner token after the long real seeding setup.
  ownerLogin = await seedLogin(ownerName);
  const groupName = `Scale Group ${suffix}`;
  const group = await createGroup(ownerLogin.access_token, groupName, targets.map(target => target.user.id));
  const detail = await api('collaboration', `/v1/rooms/${group.id}`, {
    headers: bearer(ownerLogin.access_token),
  });
  assert.equal(detail.member_count, memberTotal);

  const app = await launchApp(appEnv());
  t.after(async () => { await app.close().catch(() => {}); });
  const page = await app.firstWindow();
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  page.on('console', message => { if (message.type() === 'error') errors.push(message.text()); });
  await loginUi(page, ownerName, password);
  await page.locator(`[data-room-id="${group.id}"]`).waitFor({ timeout: 60000 });
  await page.locator(`[data-room-id="${group.id}"]`).click();
  await page.getByRole('heading', { name: groupName, exact: true }).waitFor({ timeout: 60000 });
  const aside = page.getByRole('complementary', { name: '群信息侧栏' });
  await aside.waitFor({ timeout: 60000 });
  await aside.getByText('500 位成员', { exact: true }).waitFor({ timeout: 60000 });
  const target = targets[invitedCount - 1];
  const targetTile = aside.locator(`[data-sidebar-member-id="${target.user.id}"]`);
  assert.equal(await targetTile.count(), 0, 'last member must not be present in the initial loaded page');
  const search = aside.getByRole('searchbox', { name: '搜索群成员' });
  await search.fill(target.display);
  // The search must load all real member pages and real profiles; finding the
  // last (499th) member proves the full real member set is searchable.
  await targetTile.waitFor({ timeout: 600000 });
  await aside.getByText('500 位成员', { exact: true }).waitFor();
  await page.screenshot({ path: 'test-results/group-layout-500-search.png' });
  await search.fill('');
  await aside.getByRole('list', { name: '群成员头像网格' }).waitFor();

  assert.ok(owner.user.id);
  assert.deepEqual(errors, []);
});
