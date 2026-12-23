import test from 'node:test';
import assert from 'node:assert/strict';
import {
  api, appEnv, bearer, dialogWithHeading, launchApp, loginApi, loginUi, registerApi,
  sendFriendRequest, services, uniqueSuffix,
} from './chat-helpers.mjs';
import { startCollaborationProxy } from './chat-collaboration-proxy.mjs';
import { contrast } from './contrast.mjs';

async function openContacts(page) {
  await page.getByRole('button', { name: '通讯录', exact: true }).click();
  await page.getByRole('heading', { name: '联系人', exact: true }).waitFor();
}

async function setSize(app, page, width, height) {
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

async function ensureApplyEnabled(page, dialog) {
  let retried = false;
  const deadline = Date.now() + 60000;
  while (Date.now() < deadline) {
    const apply = dialog.getByRole('button', { name: '应用备注', exact: true });
    if (await apply.count() && await apply.isEnabled()) return retried;
    const retry = dialog.getByRole('button', { name: '重试刷新', exact: true });
    if (!retried && await retry.count()) {
      await retry.click();
      retried = true;
    }
    await page.waitForTimeout(200);
  }
  throw new Error('batch remark dialog did not finish its authoritative sync');
}

test('real Electron contacts batch remark: empty, pending count, specified lookup, keyboard, loading and partial row error', { timeout: 300000 }, async t => {
  const suffix = uniqueSuffix();
  const userA = `cba_${suffix}`;
  const userB = `cbb_${suffix}`;
  const userC = `cbc_${suffix}`;
  const password = 'contacts batch password 123';
  const a = await registerApi(userA, password, 'Alice');
  const b = await registerApi(userB, password, 'Bob');
  const c = await registerApi(userC, password, 'Cara');
  const bLogin = await loginApi(userB, password);
  const cLogin = await loginApi(userC, password);
  let app;
  const collaborationProxy = await startCollaborationProxy({ upstream: services.collaboration });
  t.after(async () => {
    await app?.close().catch(() => {});
    await collaborationProxy.close();
  });
  app = await launchApp(appEnv({ SYNCWAVE_COLLABORATION_ENDPOINT: collaborationProxy.url }));
  const page = await app.firstWindow();
  const pageErrors = [];
  page.on('pageerror', error => pageErrors.push(error.message));
  await setSize(app, page, 1280, 800);
  await loginUi(page, userA, password);
  await openContacts(page);
  await page.getByText('暂无好友', { exact: true }).waitFor({ timeout: 20000 });

  const batchButton = page.getByRole('button', { name: '批量备注', exact: true });
  await batchButton.waitFor();
  assert.equal(await batchButton.isDisabled(), true, 'batch action is unavailable before a complete contact collection');
  await page.getByRole('button', { name: '添加朋友', exact: true }).first().click();
  await page.getByRole('heading', { name: '添加朋友', exact: true }).waitFor();
  await page.getByLabel('用户名').fill(`missing_${suffix}`);
  await page.getByRole('button', { name: '查找', exact: true }).click();
  const lookupError = page.getByRole('alert').filter({ hasText: '无法查找用户' });
  await lookupError.waitFor({ timeout: 20000 });
  assert.match(await lookupError.innerText(), /未找到该用户。/);
  await page.getByLabel('用户名').fill(userB);
  await page.getByRole('button', { name: '查找', exact: true }).click();
  await page.getByText(`@${userB}`, { exact: true }).last().waitFor({ timeout: 20000 });
  await openContacts(page);

  // B sends a real pending request; A reloads into a fresh v5 sync and accepts in the UI.
  await sendFriendRequest(bLogin.access_token, a.user.id, 'batch request');
  await page.reload();
  await page.getByRole('heading', { name: '消息', exact: true }).waitFor({ timeout: 30000 });
  await openContacts(page);
  await page.getByRole('button', { name: '新的朋友，1 条待处理申请', exact: true }).waitFor({ timeout: 30000 });
  await page.getByRole('button', { name: '新的朋友，1 条待处理申请', exact: true }).click();
  await page.getByRole('heading', { name: '新的朋友', exact: true }).waitFor();
  const bRequest = page.locator('[data-request-id]').filter({ hasText: 'Bob' });
  await bRequest.waitFor({ timeout: 30000 });
  await bRequest.getByRole('button', { name: '接受', exact: true }).click();
  await bRequest.waitFor({ state: 'detached', timeout: 30000 });
  await page.getByRole('button', { name: '新的朋友', exact: true }).waitFor({ timeout: 30000 });
  await page.getByRole('button', { name: /^我的好友/ }).click();
  await page.locator(`[data-contact-id="${b.user.id}"]`).waitFor({ timeout: 30000 });

  // C adds another real pending request and the count is independently confirmed.
  await sendFriendRequest(cLogin.access_token, a.user.id, 'second batch request');
  await page.reload();
  await page.getByRole('heading', { name: '消息', exact: true }).waitFor({ timeout: 30000 });
  await openContacts(page);
  await page.getByRole('button', { name: '新的朋友，1 条待处理申请', exact: true }).waitFor({ timeout: 30000 });
  await page.getByRole('button', { name: '新的朋友，1 条待处理申请', exact: true }).click();
  await page.getByRole('heading', { name: '新的朋友', exact: true }).waitFor();
  const cRequest = page.locator('[data-request-id]').filter({ hasText: 'Cara' });
  await cRequest.waitFor({ timeout: 30000 });
  await cRequest.getByRole('button', { name: '接受', exact: true }).click();
  await cRequest.waitFor({ state: 'detached', timeout: 30000 });
  await page.getByRole('button', { name: '新的朋友', exact: true }).waitFor({ timeout: 30000 });
  await page.getByRole('button', { name: /^我的好友/ }).click();
  await page.locator(`[data-contact-id="${c.user.id}"]`).waitFor({ timeout: 30000 });
  await page.waitForFunction(() => {
    const button = document.querySelector('button[aria-label="批量备注"]');
    return button && !button.disabled;
  }, null, { timeout: 30000 });

  // Keyboard opens the batch dialog; empty selection is a real validation error.
  await batchButton.focus();
  await page.keyboard.press('Enter');
  const dialog = dialogWithHeading(page, '批量设置备注');
  await dialog.waitFor({ timeout: 10000 });
  const apply = dialog.getByRole('button', { name: '应用备注', exact: true });
  await apply.focus();
  await page.keyboard.press('Enter');
  const validationError = dialog.getByRole('alert').filter({ hasText: '无法设置备注' });
  await validationError.waitFor();
  assert.match(await validationError.innerText(), /请至少选择一位好友。/);

  const bOption = dialog.locator(`[data-contact-id="${b.user.id}"]`);
  const cOption = dialog.locator(`[data-contact-id="${c.user.id}"]`);
  await bOption.getByText(`@${userB}`, { exact: true }).waitFor({ timeout: 20000 });
  await cOption.getByText(`@${userC}`, { exact: true }).waitFor({ timeout: 20000 });
  await bOption.focus();
  await page.keyboard.press('Space');
  await cOption.focus();
  await page.keyboard.press('Space');
  assert.equal(await bOption.getAttribute('aria-pressed'), 'true');
  assert.equal(await cOption.getAttribute('aria-pressed'), 'true');
  await dialog.getByText('已选择 2 / 100 位', { exact: true }).waitFor();
  await dialog.getByLabel('备注', { exact: true }).fill('批量备注');

  // Hold the real upstream response briefly; the UI must show its actual
  // in-flight state while the already-forwarded request awaits delivery.
  const batchGate = collaborationProxy.gateMatchingResponse('PATCH', '/v1/contacts');
  await apply.focus();
  await page.keyboard.press('Enter');
  try {
    const observed = await batchGate.observed;
    assert.equal(observed.status, 200);
    const applying = dialog.getByRole('button', { name: '正在应用…', exact: true });
    await applying.waitFor({ timeout: 10000 });
    assert.equal(await applying.getAttribute('aria-busy'), 'true');
  } finally {
    batchGate.release();
  }
  await dialog.getByText('已更新 2 位，未变化 0 位，未更新 0 位。', { exact: true }).waitFor({ timeout: 30000 });
  assert.equal(await dialog.locator('[data-outcome="updated"]').count(), 2);
  const batchSyncRetried = await ensureApplyEnabled(page, dialog);
  await contrast(page, 'contacts-batch-dialog');
  await page.screenshot({ path: 'test-results/contacts-batch-1280.png' });
  await page.keyboard.press('Escape');
  await dialog.waitFor({ state: 'detached', timeout: 10000 });
  await page.waitForFunction(() => document.activeElement?.getAttribute('aria-label') === '批量备注');
  await page.locator(`[data-contact-id="${b.user.id}"]`).getByText('批量备注', { exact: true }).waitFor({ timeout: 30000 });
  await page.locator(`[data-contact-id="${c.user.id}"]`).getByText('批量备注', { exact: true }).waitFor({ timeout: 20000 });

  // B really removes the friendship between selection and submit. The batch
  // response must report one real row error without losing C's successful update.
  await batchButton.focus();
  await page.keyboard.press('Enter');
  await dialog.waitFor({ timeout: 10000 });
  await bOption.getByText(`@${userB}`, { exact: true }).waitFor({ timeout: 20000 });
  await cOption.getByText(`@${userC}`, { exact: true }).waitFor({ timeout: 20000 });
  await bOption.focus();
  await page.keyboard.press('Space');
  await cOption.focus();
  await page.keyboard.press('Space');
  await dialog.getByLabel('备注', { exact: true }).fill('部分成功');
  await api('collaboration', `/v1/contacts/${a.user.id}`, {
    method: 'DELETE',
    headers: bearer(bLogin.access_token),
  });
  await dialog.getByRole('button', { name: '应用备注', exact: true }).focus();
  await page.keyboard.press('Enter');
  await dialog.getByText('已更新 1 位，未变化 0 位，未更新 1 位。', { exact: true }).waitFor({ timeout: 30000 });
  const rowError = dialog.locator('[data-outcome="error"]').filter({ hasText: '未更新：你们当前不是好友。' });
  await rowError.waitFor({ timeout: 10000 });
  const partialSyncRetried = await ensureApplyEnabled(page, dialog);
  await page.keyboard.press('Escape');
  await dialog.waitFor({ state: 'detached', timeout: 10000 });
  await page.waitForFunction(() => document.activeElement?.getAttribute('aria-label') === '批量备注');
  await page.locator(`[data-contact-id="${b.user.id}"]`).waitFor({ state: 'detached', timeout: 30000 });
  await page.locator(`[data-contact-id="${c.user.id}"]`).getByText('部分成功', { exact: true }).waitFor({ timeout: 30000 });

  // Narrow desktop path: the new action/dialog must not introduce horizontal overflow.
  await setSize(app, page, 390, 640);
  await batchButton.focus();
  await page.keyboard.press('Enter');
  await dialog.waitFor({ timeout: 10000 });
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth), true);
  await page.screenshot({ path: 'test-results/contacts-batch-390.png' });
  await page.keyboard.press('Escape');
  await dialog.waitFor({ state: 'detached', timeout: 10000 });
  await page.waitForFunction(() => document.activeElement?.getAttribute('aria-label') === '批量备注');

  assert.deepEqual(pageErrors, []);
  console.log(JSON.stringify({
    result: 'passed',
    emptyStateObserved: true,
    pendingCountObserved: '新的朋友，1 条待处理申请',
    specifiedLookupError: '未找到该用户。',
    batchLoadingObserved: true,
    batchResult: '2 updated, 0 unchanged, 0 error',
    batchSyncRetried,
    partialRowResult: '1 updated, 0 unchanged, 1 error',
    partialSyncRetried,
    focusReturned: true,
    narrowWidthOverflow: false,
    fixture: { userA: a.user.id, userB: b.user.id, userC: c.user.id },
  }));
});
