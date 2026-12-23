import test from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import {
  appEnv,
  launchApp,
  loginApi,
  loginUi,
  makeFriends,
  registerApi,
  uniqueSuffix,
} from './chat-helpers.mjs';

const fixturePath = '/mnt/c/Project/开发项目/devSphere/syncwave-rust/tests/fixture/identity_session_fixture.sh';

function sessionFixture(mode, username) {
  return execFileSync('wsl', [
    '-d', 'Ubuntu-22.04', '--exec', 'env',
    'SYNCWAVE_ENV_FILE=/mnt/c/Project/开发项目/devSphere/syncwave-rust/social.it.infra.env',
    'PG_CONTAINER=syncwave-social-it-postgres-1',
    'PG_ADMIN_USER=syncwave_fixture_admin',
    'PG_IDENTITY_DB=syncwave_identity',
    'bash', fixturePath, mode, username,
  ], { encoding: 'utf8' }).trim();
}

test('Moments recovers after access expiry and leaves the session on revocation', { timeout: 240000 }, async t => {
  const suffix = uniqueSuffix();
  const password = 'moments session password 123';
  const aName = `momentssessiona_${suffix}`;
  const bName = `momentssessionb_${suffix}`;
  await registerApi(aName, password, 'Session Alice');
  const b = await registerApi(bName, password, 'Session Bob');
  const loginA = await loginApi(aName, password);
  const loginB = await loginApi(bName, password);
  await makeFriends(loginA.access_token, loginB.access_token, b.user.id);
  const friendMoment = `session friend moment ${suffix}`;
  const created = await fetch('http://127.0.0.1:17006/v1/moments', {
    method: 'POST',
    headers: { authorization: `Bearer ${loginB.access_token}`, 'content-type': 'application/json' },
    body: JSON.stringify({
      client_moment_id: `session-${suffix}`,
      content: friendMoment,
      media: [],
      visibility: 'friends',
    }),
  });
  assert.equal(created.status, 201);
  const app = await launchApp(appEnv());
  t.after(async () => { await app.close().catch(() => {}); });
  const page = await app.firstWindow();
  await loginUi(page, aName, password);
  await page.getByRole('button', { name: '朋友圈', exact: true }).click();
  await page.getByRole('heading', { name: '朋友圈', exact: true }).waitFor({ timeout: 20000 });
  await page.getByText(friendMoment, { exact: true }).waitFor({ timeout: 30000 });

  assert.match(sessionFixture('expire-access', aName), /^expired=[1-9]/);
  await page.reload();
  await page.getByRole('heading', { name: '朋友圈', exact: true }).waitFor({ timeout: 30000 });
  await page.getByText(friendMoment, { exact: true }).waitFor({ timeout: 30000 });

  assert.match(sessionFixture('revoke', aName), /^revoked=[1-9]/);
  await page.reload();
  await page.getByRole('heading', { name: '登录', exact: true }).waitFor({ timeout: 30000 });
  assert.equal(await page.getByText(friendMoment, { exact: true }).count(), 0);
});
