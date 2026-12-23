import test from 'node:test';
import assert from 'node:assert/strict';
import {
  appEnv, launchApp, loginApi, loginUi, registerApi, uniqueSuffix,
} from './chat-helpers.mjs';

test('Moments feed pages older items and refreshes from the real service', { timeout: 240000 }, async t => {
  const suffix = uniqueSuffix();
  const username = `momentspages_${suffix}`;
  const password = 'moments pages password 123';
  await registerApi(username, password, 'Moments Pages');
  const login = await loginApi(username, password);
  for (let index = 0; index < 21; index += 1) {
    const created = await fetch('http://127.0.0.1:17006/v1/moments', {
      method: 'POST',
      headers: { authorization: `Bearer ${login.access_token}`, 'content-type': 'application/json' },
      body: JSON.stringify({
        client_moment_id: `pages-${suffix}-${index}`,
        content: `paged moment ${index} ${suffix}`,
        media: [],
        visibility: 'private',
      }),
    });
    assert.equal(created.status, 201);
  }
  const app = await launchApp(appEnv());
  t.after(async () => { await app.close().catch(() => {}); });
  const page = await app.firstWindow();
  await loginUi(page, username, password);
  await page.getByRole('button', { name: '朋友圈', exact: true }).click();
  await page.getByRole('heading', { name: '朋友圈', exact: true }).waitFor({ timeout: 20000 });
  await page.getByText(`paged moment 20 ${suffix}`, { exact: true }).waitFor({ timeout: 30000 });
  assert.equal(await page.getByText(`paged moment 0 ${suffix}`, { exact: true }).count(), 0);
  const more = page.getByRole('button', { name: '加载更多', exact: true });
  await more.waitFor({ timeout: 20000 });
  await more.click();
  await page.getByText(`paged moment 0 ${suffix}`, { exact: true }).waitFor({ timeout: 30000 });

  await page.reload();
  await page.getByRole('heading', { name: '朋友圈', exact: true }).waitFor({ timeout: 30000 });
  await page.getByText(`paged moment 20 ${suffix}`, { exact: true }).waitFor({ timeout: 30000 });
  assert.equal(await page.getByText(`paged moment 0 ${suffix}`, { exact: true }).count(), 0);
  await page.getByRole('button', { name: '加载更多', exact: true }).waitFor({ timeout: 20000 });
});
