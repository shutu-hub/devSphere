import test from 'node:test';
import assert from 'node:assert/strict';
import path from 'node:path';
import { mkdir } from 'node:fs/promises';
import {
  appEnv,
  dialogWithHeading,
  launchApp,
  loginApi,
  loginUi,
  makeFriends,
  registerApi,
  uniqueSuffix,
} from './chat-helpers.mjs';

test('Moments relation cache clears after real unfriend and block actions', { timeout: 300000 }, async t => {
  const suffix = uniqueSuffix();
  const password = 'moments relations password 123';
  const aName = `relationsmomentsa_${suffix}`;
  const bName = `relationsmomentsb_${suffix}`;
  await registerApi(aName, password, 'Relations Alice');
  const b = await registerApi(bName, password, 'Relations Bob');
  const loginA = await loginApi(aName, password);
  const loginB = await loginApi(bName, password);
  await makeFriends(loginA.access_token, loginB.access_token, b.user.id);
  const friendMoment = `relations friend moment ${suffix}`;
  const created = await fetch('http://127.0.0.1:17006/v1/moments', {
    method: 'POST',
    headers: { authorization: `Bearer ${loginB.access_token}`, 'content-type': 'application/json' },
    body: JSON.stringify({
      client_moment_id: `relations-${suffix}`,
      content: friendMoment,
      media: [],
      visibility: 'friends',
    }),
  });
  assert.equal(created.status, 201);
  const evidence = path.resolve('../docs/engineering/evidence/social-moments/20261218-apply/e2e-relations');
  await mkdir(evidence, { recursive: true });
  const app = await launchApp(appEnv());
  t.after(async () => { await app.close().catch(() => {}); });
  const page = await app.firstWindow();
  await loginUi(page, aName, password);

  async function openContacts() {
    await page.getByRole('button', { name: '通讯录', exact: true }).click();
    await page.getByRole('heading', { name: '联系人', exact: true }).waitFor({ timeout: 20000 });
    await page.locator(`[data-contact-id="${b.user.id}"]`).waitFor({ timeout: 30000 });
  }

  async function openProfile() {
    await page.locator(`[data-contact-id="${b.user.id}"]`).click();
    await page.getByRole('heading', { name: '联系人资料', exact: true }).waitFor({ timeout: 20000 });
  }

  async function openMoments() {
    await page.getByRole('button', { name: '朋友圈', exact: true }).click();
    await page.getByRole('heading', { name: '朋友圈', exact: true }).waitFor({ timeout: 20000 });
  }

  await openMoments();
  await page.getByText(friendMoment, { exact: true }).waitFor({ timeout: 30000 });

  await openContacts();
  await openProfile();
  await page.getByRole('button', { name: '更多联系人操作' }).click();
  await page.getByRole('menuitem', { name: '解除好友', exact: true }).click();
  const unfriend = dialogWithHeading(page, '解除好友');
  await unfriend.waitFor();
  await unfriend.getByRole('button', { name: '解除好友', exact: true }).click();
  await page.getByRole('button', { name: '添加朋友', exact: true }).last().waitFor({ timeout: 30000 });
  await openMoments();
  await page.waitForFunction(
    text => !Array.from(document.querySelectorAll('[data-moment-id]')).some(element => element.textContent.includes(text)),
    friendMoment,
    { timeout: 30000 },
  );

  await makeFriends(loginA.access_token, loginB.access_token, b.user.id);
  await page.reload();
  await page.getByRole('heading', { name: '朋友圈', exact: true }).waitFor({ timeout: 30000 });
  await page.getByText(friendMoment, { exact: true }).waitFor({ timeout: 30000 });

  await openContacts();
  await openProfile();
  await page.getByRole('button', { name: '更多联系人操作' }).click();
  await page.getByRole('menuitem', { name: '加入黑名单', exact: true }).click();
  const block = dialogWithHeading(page, '加入黑名单');
  await block.waitFor();
  await block.getByRole('button', { name: '加入黑名单', exact: true }).click();
  await page.getByText('已加入黑名单', { exact: true }).waitFor({ timeout: 30000 });
  await openMoments();
  await page.waitForFunction(
    text => !Array.from(document.querySelectorAll('[data-moment-id]')).some(element => element.textContent.includes(text)),
    friendMoment,
    { timeout: 30000 },
  );
  await page.screenshot({ path: path.join(evidence, `relation-hidden-${suffix}.png`), animations: 'disabled' });
});
