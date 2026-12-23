import test from 'node:test';
import assert from 'node:assert/strict';
import {
  appEnv, dialogWithHeading, launchApp, loginUi, registerApi, uniqueSuffix,
} from './chat-helpers.mjs';
import { fixtureScreenshotPath } from './chat-candidate-fixture.mjs';
import { contrast } from './contrast.mjs';

async function openContacts(page) {
  await page.getByRole('button', { name: '通讯录', exact: true }).click();
  await page.getByRole('heading', { name: '联系人', exact: true }).waitFor();
}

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
  await page.waitForTimeout(200);
}

test('real Electron G2 contacts: requests, remark, unfriend read-only history, re-add, block privacy and blocklist', { timeout: 360000 }, async t => {
  const suffix = uniqueSuffix();
  const userA = `conta_${suffix}`;
  const userB = `contb_${suffix}`;
  const password = 'g2 contacts password 123';
  const a = await registerApi(userA, password, 'Alice');
  const b = await registerApi(userB, password, 'Bob');
  const appA = await launchApp(appEnv());
  const appB = await launchApp(appEnv());
  t.after(async () => { await Promise.all([appA.close().catch(() => {}), appB.close().catch(() => {})]); });
  const pageA = await appA.firstWindow();
  const pageB = await appB.firstWindow();
  const errors = [];
  for (const [name, page] of [['A', pageA], ['B', pageB]]) {
    page.on('pageerror', error => errors.push(`${name}: ${error.message}`));
    page.on('console', message => { if (message.type() === 'error') errors.push(`${name}: ${message.text()}`); });
  }
  await loginUi(pageA, userA, password);
  await loginUi(pageB, userB, password);

  await openContacts(pageA);
  await pageA.getByText('暂无好友', { exact: true }).waitFor({ timeout: 20000 });
  await pageA.getByRole('button', { name: '添加朋友', exact: true }).first().waitFor();
  await resize(appA, pageA, 1280, 800);
  await contrast(pageA, 'contacts-1280');
  await pageA.screenshot({ path: fixtureScreenshotPath('contacts-1280.png') });

  await pageA.getByRole('button', { name: '添加朋友', exact: true }).first().click();
  await pageA.getByRole('heading', { name: '添加朋友', exact: true }).waitFor();
  await pageA.getByLabel('用户名').fill(userB);
  await pageA.getByRole('button', { name: '查找', exact: true }).click();
  await pageA.getByText(`@${userB}`, { exact: true }).last().waitFor({ timeout: 20000 });
  await pageA.getByLabel('附言（可选）').fill('你好，我是 Alice');
  await pageA.getByRole('button', { name: '发送好友申请', exact: true }).click();
  await pageA.getByText('好友申请已发送。', { exact: true }).waitFor({ timeout: 30000 });
  await openContacts(pageA);
  await pageA.getByRole('button', { name: /^新的朋友/ }).click();
  await pageA.getByRole('heading', { name: '新的朋友', exact: true }).waitFor();
  const outgoing = pageA.locator('[data-request-id]').filter({ hasText: 'Bob' });
  await outgoing.waitFor({ timeout: 20000 });
  await outgoing.getByRole('button', { name: '取消申请', exact: true }).waitFor();

  // Device B sees and accepts the real request in its own Electron window.
  await pageB.reload();
  await pageB.getByRole('heading', { name: '消息', exact: true }).waitFor({ timeout: 30000 });
  await openContacts(pageB);
  await pageB.getByRole('button', { name: /^新的朋友/ }).click();
  const incoming = pageB.locator('[data-request-id]').filter({ hasText: 'Alice' });
  await incoming.waitFor({ timeout: 30000 });
  await incoming.getByRole('button', { name: '接受', exact: true }).click();
  await incoming.waitFor({ state: 'detached', timeout: 30000 });
  await pageB.getByRole('button', { name: '消息', exact: true }).click();
  await pageB.getByRole('heading', { name: '消息', exact: true }).waitFor();
  await openContacts(pageB);
  await pageB.locator(`[data-contact-id="${a.user.id}"]`).waitFor({ timeout: 30000 });

  // Device A converges through a fresh complete sync v5 round (no contact WS frames).
  await pageA.reload();
  await pageA.getByRole('heading', { name: '消息', exact: true }).waitFor({ timeout: 30000 });
  await openContacts(pageA);
  await pageA.locator(`[data-contact-id="${b.user.id}"]`).waitFor({ timeout: 30000 });

  // 390px single-column path and contact detail.
  await resize(appA, pageA, 390, 640);
  await pageA.locator(`[data-contact-id="${b.user.id}"]`).click();
  await pageA.getByRole('button', { name: '返回通讯录', exact: true }).waitFor();
  assert.equal(await pageA.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth), true);
  await pageA.screenshot({ path: fixtureScreenshotPath('contacts-390.png') });
  await pageA.getByRole('button', { name: '返回通讯录', exact: true }).click();
  await resize(appA, pageA, 1280, 800);

  await pageA.locator(`[data-contact-id="${b.user.id}"]`).click();
  await pageA.getByRole('heading', { name: '联系人资料', exact: true }).waitFor();
  await pageA.getByText(`@${userB}`, { exact: true }).last().waitFor();
  const search = pageA.getByRole('searchbox', { name: '搜索联系人' });
  assert.equal(await search.evaluate(input => getComputedStyle(input).backgroundColor), 'rgba(0, 0, 0, 0)');
  const more = pageA.getByRole('button', { name: '更多联系人操作', exact: true });
  assert.equal(await pageA.getByRole('button', { name: '发消息', exact: true }).isVisible(), true);
  assert.equal(await more.getAttribute('aria-expanded'), 'false');
  await more.click();
  const menu = pageA.getByRole('menu');
  await menu.waitFor();
  assert.deepEqual(await menu.getByRole('menuitem').allTextContents(), ['编辑备注', '朋友圈权限', '解除好友', '加入黑名单']);
  await pageA.screenshot({ path: fixtureScreenshotPath('contacts-actions.png') });
  await menu.getByRole('menuitem', { name: '编辑备注', exact: true }).click();
  const remarkDialog = dialogWithHeading(pageA, '编辑备注');
  await remarkDialog.waitFor();
  await remarkDialog.getByLabel('备注', { exact: true }).fill('老友');
  await remarkDialog.getByRole('button', { name: '保存', exact: true }).click();
  await remarkDialog.waitFor({ state: 'detached', timeout: 30000 });
  await pageA.getByRole('heading', { name: '老友', exact: true }).waitFor({ timeout: 20000 });
  await pageA.getByRole('button', { name: /^我的好友/ }).click();
  await pageA.locator(`[data-contact-id="${b.user.id}"]`).getByText('老友', { exact: true }).waitFor({ timeout: 20000 });
  await pageA.locator(`[data-contact-id="${b.user.id}"]`).click();
  await pageA.getByRole('heading', { name: '联系人资料', exact: true }).waitFor();
  // B must not see A's private remark.
  await pageB.locator(`[data-contact-id="${a.user.id}"]`).click();
  await pageB.getByText(`@${userA}`, { exact: true }).last().waitFor();
  assert.equal(await pageB.getByText('老友', { exact: true }).count(), 0);

  await pageA.getByRole('button', { name: '发消息', exact: true }).click();
  await pageA.getByRole('heading', { name: '老友', exact: true }).waitFor({ timeout: 20000 });
  await pageA.getByLabel('输入消息').fill('history stays');
  await pageA.getByRole('button', { name: '发送', exact: true }).click();
  const logA = pageA.getByRole('log', { name: '消息列表' });
  await logA.getByText('history stays', { exact: true }).waitFor({ timeout: 20000 });

  await pageA.getByRole('button', { name: '资料', exact: true }).click();
  let sheet = dialogWithHeading(pageA, '联系人资料');
  await sheet.waitFor();
  await sheet.getByRole('button', { name: '更多联系人操作' }).click();
  await pageA.getByRole('menuitem', { name: '解除好友', exact: true }).click();
  const unfriend = dialogWithHeading(pageA, '解除好友');
  await unfriend.waitFor();
  await unfriend.getByRole('button', { name: '解除好友', exact: true }).click();
  await unfriend.waitFor({ state: 'detached' });
  await pageA.waitForFunction(() => document.activeElement?.textContent === '联系人资料');
  await sheet.getByRole('button', { name: '添加朋友', exact: true }).waitFor({ timeout: 30000 });
  await sheet.getByRole('button', { name: '关闭', exact: true }).click();
  await sheet.waitFor({ state: 'detached' });
  await pageA.getByText('你们当前不是好友，无法发送消息。', { exact: true }).waitFor({ timeout: 30000 });
  assert.equal(await pageA.getByLabel('输入消息').isDisabled(), true);
  await logA.getByText('history stays', { exact: true }).waitFor();

  // Device B converges to the real contact removal too.
  await pageB.reload();
  await pageB.getByRole('heading', { name: '消息', exact: true }).waitFor({ timeout: 30000 });
  await openContacts(pageB);
  await pageB.getByText('暂无好友', { exact: true }).waitFor({ timeout: 30000 });
  await pageB.getByRole('button', { name: /^新的朋友/ }).waitFor();

  // Re-add through the composer's real read-only path.
  await pageA.getByRole('button', { name: '添加朋友', exact: true }).click();
  const addAgain = dialogWithHeading(pageA, '添加朋友');
  await addAgain.waitFor();
  await addAgain.getByText(`@${userB}`, { exact: true }).waitFor({ timeout: 20000 });
  await addAgain.getByRole('button', { name: '发送好友申请', exact: true }).click();
  await addAgain.getByText('好友申请已发送。', { exact: true }).waitFor({ timeout: 30000 });
  await addAgain.getByRole('button', { name: '关闭', exact: true }).click();
  await addAgain.waitFor({ state: 'detached' });
  await pageA.getByText('好友申请已发送，等待对方接受。', { exact: true }).waitFor({ timeout: 30000 });

  await pageB.reload();
  await pageB.getByRole('heading', { name: '消息', exact: true }).waitFor({ timeout: 30000 });
  await openContacts(pageB);
  await pageB.getByRole('button', { name: /^新的朋友/ }).click();
  const incomingAgain = pageB.locator('[data-request-id]').filter({ hasText: 'Alice' });
  await incomingAgain.waitFor({ timeout: 30000 });
  await incomingAgain.getByRole('button', { name: '接受', exact: true }).click();
  await incomingAgain.waitFor({ state: 'detached', timeout: 30000 });

  await pageA.reload();
  await pageA.getByRole('heading', { name: '消息', exact: true }).waitFor({ timeout: 30000 });
  const directRow = pageA.getByRole('button', { name: /Bob/ });
  await directRow.waitFor({ timeout: 30000 });
  await directRow.click();
  await pageA.getByRole('heading', { name: 'Bob', exact: true }).waitFor();
  await pageA.getByLabel('输入消息').fill('second chance');
  await pageA.getByRole('button', { name: '发送', exact: true }).click();
  await pageA.getByRole('log', { name: '消息列表' }).getByText('second chance', { exact: true }).waitFor({ timeout: 20000 });

  // Block: atomic unfriend + private blocklist + old history remains readable.
  await pageA.getByRole('button', { name: '资料', exact: true }).click();
  sheet = dialogWithHeading(pageA, '联系人资料');
  await sheet.waitFor();
  await sheet.getByRole('button', { name: '更多联系人操作' }).click();
  await pageA.getByRole('menuitem', { name: '加入黑名单', exact: true }).click();
  const blockConfirm = dialogWithHeading(pageA, '加入黑名单');
  await blockConfirm.waitFor();
  await blockConfirm.getByRole('button', { name: '加入黑名单', exact: true }).click();
  await sheet.getByText('已加入黑名单', { exact: true }).waitFor({ timeout: 30000 });
  await sheet.getByRole('button', { name: '关闭', exact: true }).click();
  await sheet.waitFor({ state: 'detached' });
  await pageA.getByText('你已将对方加入黑名单，无法发送消息。', { exact: true }).waitFor({ timeout: 30000 });
  await pageA.getByRole('log', { name: '消息列表' }).getByText('second chance', { exact: true }).waitFor();

  await openContacts(pageA);
  await pageA.getByRole('button', { name: '黑名单', exact: true }).click();
  const blockRow = pageA.locator(`[data-block-id="${b.user.id}"]`);
  await blockRow.waitFor({ timeout: 30000 });
  await blockRow.getByText('Bob', { exact: true }).waitFor();

  // The blocked user only sees a generic failure, never a block status.
  await pageB.reload();
  await pageB.getByRole('heading', { name: '消息', exact: true }).waitFor({ timeout: 30000 });
  await openContacts(pageB);
  await pageB.getByRole('button', { name: '添加朋友', exact: true }).first().click();
  await pageB.getByLabel('用户名').fill(userA);
  await pageB.getByRole('button', { name: '查找', exact: true }).click();
  await pageB.getByText(`@${userA}`, { exact: true }).last().waitFor({ timeout: 20000 });
  await pageB.getByRole('button', { name: '发送好友申请', exact: true }).click();
  const genericError = pageB.getByRole('alert').filter({ hasText: '无法发送好友申请' });
  await genericError.waitFor({ timeout: 30000 });
  const genericText = await genericError.innerText();
  assert.ok(genericText.includes('暂时无法发送好友申请。'));
  assert.equal(genericText.includes('拉黑'), false);
  assert.equal(genericText.includes('黑名单'), false);

  // Unblock does not restore the friendship, but new contact actions are allowed.
  await pageA.getByRole('button', { name: '移出黑名单', exact: true }).click();
  await pageA.locator(`[data-block-id="${b.user.id}"]`).waitFor({ state: 'detached', timeout: 30000 });
  await pageA.getByText('黑名单为空', { exact: true }).waitFor();
  await pageA.getByRole('button', { name: '消息', exact: true }).click();
  await pageA.getByRole('button', { name: /Bob/ }).click();
  await pageA.getByText('你们当前不是好友，无法发送消息。', { exact: true }).waitFor({ timeout: 30000 });
  assert.equal(await pageA.getByLabel('输入消息').isDisabled(), true);
  assert.deepEqual(errors, []);
});
