import test from 'node:test';
import assert from 'node:assert/strict';
import path from 'node:path';
import { mkdir } from 'node:fs/promises';
import {
  appEnv,
  launchApp,
  loginApi,
  loginUi,
  makeFriends,
  registerApi,
  uniqueSuffix,
} from './chat-helpers.mjs';

test('Moments privacy UI hides and reveals a friend moment through real settings', { timeout: 300000 }, async t => {
  const suffix = uniqueSuffix();
  const password = 'moments privacy password 123';
  const aName = `privacymomentsa_${suffix}`;
  const bName = `privacymomentsb_${suffix}`;
  await registerApi(aName, password, 'Privacy Alice');
  const b = await registerApi(bName, password, 'Privacy Bob');
  const loginA = await loginApi(aName, password);
  const loginB = await loginApi(bName, password);
  await makeFriends(loginA.access_token, loginB.access_token, b.user.id);
  const friendMoment = `privacy friend moment ${suffix}`;
  const aliceMoment = `privacy alice moment ${suffix}`;
  const created = await fetch('http://127.0.0.1:17006/v1/moments', {
    method: 'POST',
    headers: { authorization: `Bearer ${loginB.access_token}`, 'content-type': 'application/json' },
    body: JSON.stringify({
      client_moment_id: `privacy-${suffix}`,
      content: friendMoment,
      media: [],
      visibility: 'friends',
    }),
  });
  assert.equal(created.status, 201);
  const aliceCreated = await fetch('http://127.0.0.1:17006/v1/moments', {
    method: 'POST',
    headers: { authorization: `Bearer ${loginA.access_token}`, 'content-type': 'application/json' },
    body: JSON.stringify({
      client_moment_id: `privacy-alice-${suffix}`,
      content: aliceMoment,
      media: [],
      visibility: 'friends',
    }),
  });
  assert.equal(aliceCreated.status, 201);
  const evidence = path.resolve('../docs/engineering/evidence/social-moments/20261218-apply/e2e-privacy');
  await mkdir(evidence, { recursive: true });
  const app = await launchApp(appEnv());
  t.after(async () => { await app.close().catch(() => {}); });
  const page = await app.firstWindow();
  await loginUi(page, aName, password);
  async function feedContains(token, text) {
    const response = await fetch('http://127.0.0.1:17006/v1/moments/feed?limit=20', {
      headers: { authorization: `Bearer ${token}` },
    });
    assert.equal(response.status, 200);
    const body = await response.json();
    return body.items.some(item => item.content === text);
  }
  assert.equal(await feedContains(loginB.access_token, aliceMoment), true);

  async function openContacts() {
    await page.getByRole('button', { name: '通讯录', exact: true }).click();
    await page.getByRole('heading', { name: '联系人', exact: true }).waitFor({ timeout: 20000 });
    await page.locator(`[data-contact-id="${b.user.id}"]`).waitFor({ timeout: 30000 });
  }

  async function openProfile() {
    await page.locator(`[data-contact-id="${b.user.id}"]`).click();
    await page.getByRole('heading', { name: '联系人资料', exact: true }).waitFor({ timeout: 20000 });
    await page.getByRole('button', { name: '更多联系人操作' }).click();
    await page.getByRole('menuitem', { name: '朋友圈权限', exact: true }).click();
    const dialog = page.getByRole('dialog', { name: '朋友圈权限', exact: true });
    await dialog.getByRole('switch').first().waitFor({ timeout: 20000 });
    return dialog;
  }

  async function closePrivacy(dialog) {
    await dialog.getByRole('button', { name: '关闭朋友圈权限' }).click();
    await dialog.waitFor({ state: 'detached' });
  }

  async function switchState(label, checked) {
    await page.waitForFunction(({ label, checked }) => {
      const switches = Array.from(document.querySelectorAll('[role="switch"]'));
      return switches.some(element => element.textContent.includes(label) &&
        element.getAttribute('aria-checked') === String(checked) && !element.disabled);
    }, { label, checked }, { timeout: 20000 });
  }

  await openContacts();
  await page.getByRole('button', { name: '朋友圈', exact: true }).click();
  await page.getByRole('heading', { name: '朋友圈', exact: true }).waitFor({ timeout: 20000 });
  await page.getByText(friendMoment, { exact: true }).waitFor({ timeout: 30000 });
  await page.getByText(aliceMoment, { exact: true }).waitFor({ timeout: 30000 });
  await page.screenshot({ path: path.join(evidence, `friend-visible-${suffix}.png`), animations: 'disabled' });

  await openContacts();
  let section = await openProfile();
  let hideTheir = section.getByRole('switch').filter({ hasText: '不看他' });
  assert.equal(await hideTheir.getAttribute('aria-checked'), 'false');
  await hideTheir.click();
  await switchState('不看他', true);
  await closePrivacy(section);
  await page.getByRole('button', { name: '朋友圈', exact: true }).click();
  await page.getByRole('heading', { name: '朋友圈', exact: true }).waitFor({ timeout: 20000 });
  await page.getByText(aliceMoment, { exact: true }).waitFor({ timeout: 30000 });
  assert.equal(await page.getByText(friendMoment, { exact: true }).count(), 0);
  await page.screenshot({ path: path.join(evidence, `friend-hidden-${suffix}.png`), animations: 'disabled' });

  await openContacts();
  section = await openProfile();
  hideTheir = section.getByRole('switch').filter({ hasText: '不看他' });
  await hideTheir.click();
  await switchState('不看他', false);
  await closePrivacy(section);
  await page.getByRole('button', { name: '朋友圈', exact: true }).click();
  await page.getByRole('heading', { name: '朋友圈', exact: true }).waitFor({ timeout: 20000 });
  await page.getByText(friendMoment, { exact: true }).waitFor({ timeout: 30000 });
  await page.screenshot({ path: path.join(evidence, `friend-revealed-${suffix}.png`), animations: 'disabled' });

  await openContacts();
  section = await openProfile();
  const hideMine = section.getByRole('switch').filter({ hasText: '不让他' });
  assert.equal(await hideMine.getAttribute('aria-checked'), 'false');
  await hideMine.click();
  await switchState('不让他', true);
  assert.equal(await feedContains(loginB.access_token, aliceMoment), false);
  await hideMine.click();
  await switchState('不让他', false);
  assert.equal(await feedContains(loginB.access_token, aliceMoment), true);
});
