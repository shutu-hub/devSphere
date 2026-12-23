import test from 'node:test';
import assert from 'node:assert/strict';
import {
  api, appEnv, bearer, createGroup, dialogWithHeading, launchApp, loginApi, loginUi, makeFriends,
  openMemberActions, registerApi, uniqueSuffix,
} from './chat-helpers.mjs';

test('real member epoch conflict refreshes the member list and allows an explicit retry', { timeout: 90000 }, async t => {
  const suffix = uniqueSuffix();
  const userA = `epocha_${suffix}`;
  const userB = `epochb_${suffix}`;
  const password = 'member conflict password 123';
  const groupName = `Epoch ${suffix}`;
  await registerApi(userA, password);
  const b = await registerApi(userB, password, 'Bob');
  const loginA = await loginApi(userA, password);
  const loginB = await loginApi(userB, password);
  await makeFriends(loginA.access_token, loginB.access_token, b.user.id);
  const group = await createGroup(loginA.access_token, groupName, [b.user.id]);
  const headers = { authorization: `Bearer ${loginA.access_token}` };
  const initialMembers = await api('collaboration', `/v1/rooms/${group.id}/members`, { headers });
  const initialB = initialMembers.items.find(member => member.user_id === b.user.id);
  assert.ok(initialB);

  const app = await launchApp(appEnv(), { groupInfoSheet: true });
  t.after(async () => { await app.close().catch(() => {}); });
  const page = await app.firstWindow();
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  page.on('console', message => { if (message.type() === 'error') errors.push(message.text()); });
  await loginUi(page, userA, password);
  await page.getByRole('button', { name: new RegExp(groupName) }).click();
  await page.getByRole('button', { name: '群信息', exact: true }).click();
  const sheet = dialogWithHeading(page, '群信息');
  await sheet.waitFor();
  const userBRow = sheet.locator(`[data-member-id="${b.user.id}"]`);
  await userBRow.waitFor({ timeout: 20000 });

  await api('collaboration', `/v1/rooms/${group.id}/members/${b.user.id}?expected_epoch=${initialB.membership_epoch}`, {
    method: 'DELETE', headers,
  });
  await api('collaboration', `/v1/rooms/${group.id}/members`, {
    method: 'POST', headers: bearer(loginA.access_token), body: JSON.stringify({ user_id: b.user.id }),
  });
  const afterRejoin = await api('collaboration', `/v1/rooms/${group.id}/members`, { headers });
  const rejoinB = afterRejoin.items.find(member => member.user_id === b.user.id);
  assert.ok(rejoinB);
  assert.ok(rejoinB.membership_epoch > initialB.membership_epoch);

  let menu = await openMemberActions(page, b.user.id);
  await menu.getByRole('menuitem', { name: '禁言 24 小时', exact: true }).click();
  await sheet.getByRole('alert').filter({ hasText: '成员状态已变化，请刷新后重试。' }).waitFor({ timeout: 20000 });
  // The 409 refresh reloads the member page (new epoch) before the row is actionable again.
  await page.waitForFunction(({ userId }) => {
    const row = document.querySelector(`[data-member-id="${userId}"]`);
    return Boolean(row) && !row.querySelector('button[disabled]');
  }, { userId: b.user.id }, { timeout: 20000 });
  menu = await openMemberActions(page, b.user.id);
  await menu.getByRole('menuitem', { name: '禁言 24 小时', exact: true }).click();
  await userBRow.getByText('已禁言', { exact: true }).waitFor({ timeout: 20000 });
  await sheet.getByRole('button', { name: '关闭', exact: true }).click();
  await sheet.waitFor({ state: 'detached' });
  assert.equal(await page.evaluate(() => document.activeElement?.getAttribute('aria-label') === '群信息'), true);
  assert.deepEqual(errors, []);
});
