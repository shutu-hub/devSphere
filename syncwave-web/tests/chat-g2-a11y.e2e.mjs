import test from 'node:test';
import assert from 'node:assert/strict';
import {
  api, appEnv, bearer, createDirect, createGroup, dialogWithHeading, launchApp, loginApi, loginUi,
  makeFriends, openMemberActions, registerApi, sendApi, uniqueSuffix,
} from './chat-helpers.mjs';
import { contrast } from './contrast.mjs';

async function resize(app, page, width, height) {
  if (width < 960) {
    await app.evaluate(({ BrowserWindow }) => {
      BrowserWindow.getAllWindows()[0].setMinimumSize(390, 640);
    });
  }
  await app.evaluate(({ BrowserWindow }, size) => {
    BrowserWindow.getAllWindows()[0].setSize(...size);
  }, [width, height]);
  await page.waitForFunction(w => window.innerWidth === w, width);
  await page.waitForTimeout(250);
}

async function assertNoOverflow(page, label) {
  const overflow = await page.evaluate(() =>
    Math.max(document.documentElement.scrollWidth, document.body.scrollWidth) > window.innerWidth);
  assert.equal(overflow, false, `${label}: no horizontal overflow`);
}

async function assertTargets(page, label) {
  const small = await page.evaluate(() => Array.from(document.querySelectorAll('button, [role="button"]'))
    .map(element => {
      const rect = element.getBoundingClientRect();
      const style = getComputedStyle(element);
      return {
        label: element.getAttribute('aria-label') || element.textContent?.trim().slice(0, 30) || '',
        width: rect.width,
        height: rect.height,
        visible: rect.width > 0 && rect.height > 0 && style.visibility !== 'hidden' && style.display !== 'none' &&
          element.getClientRects().length > 0,
      };
    })
    .filter(item => item.visible && (item.width < 44 || item.height < 44)));
  assert.deepEqual(small, [], `${label}: interactive targets must be >=44px`);
}

async function settledContrast(page, label) {
  await page.waitForTimeout(350);
  await contrast(page, label);
}

test('real Electron G2 accessibility pass: contacts surfaces, group Sheet, direct Sheet, contrast, targets, 390px and desktop', { timeout: 240000 }, async t => {
  const suffix = uniqueSuffix();
  const userA = `a11ya_${suffix}`;
  const userB = `a11yb_${suffix}`;
  const userC = `a11yc_${suffix}`;
  const userD = `a11yd_${suffix}`;
  const password = 'g2 a11y password 123';
  const groupName = `A11y ${suffix}`;
  const a = await registerApi(userA, password, 'Alice');
  const b = await registerApi(userB, password, 'Bob');
  await registerApi(userC, password, 'Carol');
  const d = await registerApi(userD, password, 'Dave');
  const loginA = await loginApi(userA, password);
  const loginB = await loginApi(userB, password);
  const loginC = await loginApi(userC, password);
  await makeFriends(loginA.access_token, loginB.access_token, b.user.id);
  const group = await createGroup(loginA.access_token, groupName, [b.user.id]);
  const patched = await api('collaboration', `/v1/rooms/${group.id}`, {
    method: 'PATCH',
    headers: bearer(loginA.access_token),
    body: JSON.stringify({
      expected_profile_version: group.profile_version,
      name: groupName,
      announcement: '本周五发布',
    }),
  });
  assert.equal(patched.profile_version, group.profile_version + 1);
  await api('collaboration', `/v1/contacts/${b.user.id}`, {
    method: 'PATCH', headers: bearer(loginA.access_token), body: JSON.stringify({ remark: '老友' }),
  });
  await api('collaboration', '/v1/contacts/requests', {
    method: 'POST',
    headers: bearer(loginC.access_token),
    body: JSON.stringify({ target_id: a.user.id, message: '加个好友' }),
  });
  await api('collaboration', `/v1/contacts/blocks/${d.user.id}`, {
    method: 'PUT', headers: bearer(loginA.access_token),
  });
  const direct = await createDirect(loginA.access_token, b.user.id);
  await sendApi(loginA.access_token, direct.id, 'direct message');

  const app = await launchApp(appEnv());
  t.after(async () => { await app.close().catch(() => {}); });
  const page = await app.firstWindow();
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  page.on('console', message => { if (message.type() === 'error') errors.push(message.text()); });
  await loginUi(page, userA, password);

  await page.getByRole('button', { name: '通讯录', exact: true }).click();
  await page.getByRole('heading', { name: '联系人', exact: true }).waitFor();
  await page.locator(`[data-contact-id="${b.user.id}"]`).waitFor({ timeout: 20000 });
  await page.getByRole('button', { name: /^新的朋友/ }).waitFor();

  for (const [width, height] of [[960, 640], [1280, 800], [1440, 900]]) {
    await resize(app, page, width, height);
    await assertNoOverflow(page, `contacts-${width}`);
    await page.screenshot({ path: `test-results/g2-contacts-${width}.png` });
    if (width === 1280) {
      await settledContrast(page, 'g2-contacts-1280');
      await assertTargets(page, 'g2-contacts');
    }
  }

  await page.locator(`[data-contact-id="${b.user.id}"]`).click();
  await page.getByRole('heading', { name: '联系人资料', exact: true }).waitFor();
  await page.getByText('备注：老友', { exact: true }).waitFor();
  await settledContrast(page, 'g2-contact-profile');
  await page.screenshot({ path: 'test-results/g2-contact-profile.png' });
  await assertTargets(page, 'g2-contact-profile');

  await page.getByRole('button', { name: /^新的朋友/ }).click();
  await page.getByRole('heading', { name: '新的朋友', exact: true }).waitFor();
  await page.locator('[data-request-id]').first().waitFor({ timeout: 20000 });
  await settledContrast(page, 'g2-new-friends');
  await page.screenshot({ path: 'test-results/g2-new-friends.png' });
  await assertTargets(page, 'g2-new-friends');

  await page.getByRole('button', { name: '添加朋友', exact: true }).first().click();
  await page.getByRole('heading', { name: '添加朋友', exact: true }).waitFor();
  await settledContrast(page, 'g2-add-friend');
  await page.screenshot({ path: 'test-results/g2-add-friend.png' });
  await assertTargets(page, 'g2-add-friend');

  await page.getByRole('button', { name: '黑名单', exact: true }).click();
  await page.getByRole('heading', { name: '黑名单', exact: true }).waitFor();
  await page.locator(`[data-block-id="${d.user.id}"]`).waitFor({ timeout: 20000 });
  await settledContrast(page, 'g2-blocks');
  await page.screenshot({ path: 'test-results/g2-blocks.png' });
  await assertTargets(page, 'g2-blocks');

  await page.getByRole('button', { name: '消息', exact: true }).click();
  await page.getByRole('heading', { name: '消息', exact: true }).waitFor();
  await page.getByRole('button', { name: new RegExp(groupName) }).click();
  await resize(app, page, 1200, 800);
  await page.getByRole('button', { name: '群信息', exact: true }).click();

  const sheet = dialogWithHeading(page, '群信息');
  await sheet.waitFor();
  await sheet.locator(`[data-member-id="${b.user.id}"]`).waitFor({ timeout: 20000 });
  await sheet.getByText('本周五发布', { exact: true }).waitFor({ timeout: 20000 });
  await settledContrast(page, 'g2-group-sheet');
  await page.screenshot({ path: 'test-results/g2-group-sheet.png' });
  await assertTargets(page, 'g2-group-sheet');

  const menu = await openMemberActions(page, b.user.id);
  await menu.waitFor();
  await page.waitForTimeout(350);
  const smallItems = await menu.locator('[role="menuitem"]').evaluateAll(elements => elements
    .map(element => ({ text: element.textContent?.trim(), height: element.getBoundingClientRect().height }))
    .filter(item => item.height < 44));
  assert.deepEqual(smallItems, [], 'member menu items must be >=44px');
  await page.keyboard.press('Escape');
  await page.waitForFunction(() => document.activeElement?.getAttribute('aria-label')?.startsWith('成员操作'));
  await page.keyboard.press('Escape');
  await sheet.waitFor({ state: 'detached' });
  await page.waitForFunction(() => document.activeElement?.getAttribute('aria-label') === '群信息');

  await resize(app, page, 390, 640);
  await page.getByRole('button', { name: '群信息', exact: true }).click();

  const narrowSheet = dialogWithHeading(page, '群信息');
  await narrowSheet.waitFor();
  await page.waitForTimeout(300);
  const box = await narrowSheet.boundingBox();
  assert.ok(box && box.width >= 380 && box.width <= 391, `390px Sheet is full width: ${JSON.stringify(box)}`);
  await assertNoOverflow(page, 'g2-group-sheet-390');
  await settledContrast(page, 'g2-group-sheet-390');
  await page.screenshot({ path: 'test-results/g2-group-sheet-390.png' });
  await assertTargets(page, 'g2-group-sheet-390');
  await narrowSheet.getByRole('button', { name: '关闭', exact: true }).click();
  await narrowSheet.waitFor({ state: 'detached' });

  await resize(app, page, 1280, 800);
  await page.locator('aside[aria-labelledby="conversation-title"]').getByRole('button', { name: /老友/ }).click();
  await page.getByRole('heading', { name: '老友', exact: true }).waitFor();
  await page.getByRole('button', { name: '资料', exact: true }).click();
  const directSheet = dialogWithHeading(page, '联系人资料');
  await directSheet.waitFor();
  await directSheet.getByRole('button', { name: '发消息', exact: true }).waitFor({ timeout: 20000 });
  await settledContrast(page, 'g2-direct-sheet');
  await page.screenshot({ path: 'test-results/g2-direct-sheet.png' });
  await assertTargets(page, 'g2-direct-sheet');
  await directSheet.getByRole('button', { name: '关闭', exact: true }).click();
  await directSheet.waitFor({ state: 'detached' });
  assert.deepEqual(errors, []);
});
