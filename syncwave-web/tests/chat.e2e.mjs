import test from 'node:test';
import assert from 'node:assert/strict';
import {
  appEnv, api, dialogWithHeading, launchApp, loginApi, loginUi, makeFriends, openMemberActions,
  registerApi, uniqueSuffix,
} from './chat-helpers.mjs';

test('real Electron chat UI: friends select direct/group, group info, members, messages and logout', { timeout: 240000 }, async t => {
  const suffix = uniqueSuffix();
  const current = `uia_${suffix}`;
  const peer = `uib_${suffix}`;
  const added = `uic_${suffix}`;
  const password = 'real chat ui password 123';
  const groupName = `Team ${suffix}`;
  const peerUser = await registerApi(peer, password, 'Bob');
  const addedUser = await registerApi(added, password, 'Carol');
  for (const user of [peerUser.user, addedUser.user]) {
    assert.match(user.id, /^[1-9][0-9]{0,18}$/);
    assert.ok(BigInt(user.id) > 9007199254740991n, 'real Snowflake ID must exceed Number.MAX_SAFE_INTEGER');
  }
  const peerLogin = await loginApi(peer, password);
  const addedLogin = await loginApi(added, password);
  await registerApi(current, password, 'Alice');
  const loginA = await loginApi(current, password);
  // G2 real contact prerequisite for creating a direct chat / group. Created
  // before the Electron session starts so its first complete sync v5 round
  // already carries the authoritative contact collections.
  await makeFriends(loginA.access_token, peerLogin.access_token, peerUser.user.id);
  await makeFriends(loginA.access_token, addedLogin.access_token, addedUser.user.id);
  const app = await launchApp(appEnv(), { groupInfoSheet: true });
  t.after(async () => { await app.close().catch(() => {}); });
  const page = await app.firstWindow();
  const consoleErrors = [];
  page.on('pageerror', error => consoleErrors.push(error.message));
  page.on('console', message => { if (message.type() === 'error') consoleErrors.push(message.text()); });
  await loginUi(page, current, password);

  await page.getByRole('button', { name: '新建会话', exact: true }).first().click();
  let dialog = dialogWithHeading(page, '新建会话');
  await dialog.waitFor();
  const peerOption = dialog.locator(`[data-contact-id="${peerUser.user.id}"]`);
  await peerOption.waitFor({ timeout: 30000 });
  await peerOption.click();
  await dialog.getByRole('button', { name: '开始私聊', exact: true }).click();
  await dialog.waitFor({ state: 'detached' });
  await page.getByRole('heading', { name: 'Bob', exact: true }).waitFor({ timeout: 20000 });
  assert.equal(await page.evaluate(() => document.activeElement?.getAttribute('aria-label')), '新建会话');
  await page.getByLabel('输入消息').fill('direct hello');
  await page.getByRole('button', { name: '发送', exact: true }).click();
  const log = page.getByRole('log', { name: '消息列表' });
  await log.getByText('direct hello', { exact: true }).waitFor({ timeout: 20000 });
  const directMessage = page.locator('[data-message-id]').filter({ hasText: 'direct hello' });
  await directMessage.waitFor({ timeout: 20000 });
  const directMessageId = await directMessage.getAttribute('data-message-id');
  assert.match(directMessageId ?? '', /^[1-9][0-9]{0,18}$/);
  assert.ok(BigInt(directMessageId) > 9007199254740991n, 'DOM message ID must stay an exact >2^53 Snowflake string');

  await page.getByRole('button', { name: '资料', exact: true }).click();
  dialog = dialogWithHeading(page, '联系人资料');
  await dialog.waitFor();
  await dialog.getByText(`@${peer}`, { exact: true }).waitFor({ timeout: 20000 });
  assert.equal(await dialog.getByRole('button', { name: '禁言 24 小时', exact: true }).count(), 0);
  assert.equal(await dialog.getByRole('button', { name: '移除成员', exact: true }).count(), 0);
  await dialog.getByRole('button', { name: '关闭', exact: true }).click();
  await dialog.waitFor({ state: 'detached' });
  assert.equal(await page.evaluate(() => document.activeElement?.getAttribute('aria-label')), '资料');

  // The same direct pair must return the existing room instead of creating another.
  await page.getByRole('button', { name: '新建会话', exact: true }).first().click();
  dialog = dialogWithHeading(page, '新建会话');
  await dialog.waitFor();
  await dialog.locator(`[data-contact-id="${peerUser.user.id}"]`).click();
  await dialog.getByRole('button', { name: '开始私聊', exact: true }).click();
  await dialog.waitFor({ state: 'detached' });
  await page.getByRole('heading', { name: 'Bob', exact: true }).waitFor({ timeout: 20000 });

  await page.getByRole('button', { name: '新建会话', exact: true }).first().click();
  dialog = dialogWithHeading(page, '新建会话');
  await dialog.waitFor();
  await dialog.getByRole('button', { name: '群聊', exact: true }).click();
  await dialog.getByLabel('群聊名称').fill(groupName);
  await dialog.locator(`[data-contact-id="${peerUser.user.id}"]`).click();
  await dialog.getByRole('button', { name: '创建群聊', exact: true }).click();
  await dialog.waitFor({ state: 'detached' });
  await page.getByRole('heading', { name: groupName, exact: true }).waitFor({ timeout: 20000 });

  await page.getByRole('button', { name: '群信息', exact: true }).click();
  dialog = dialogWithHeading(page, '群信息');
  await dialog.waitFor();
  const peerRow = dialog.locator(`[data-member-id="${peerUser.user.id}"]`);
  await peerRow.waitFor({ timeout: 20000 });
  let menu = await openMemberActions(page, peerUser.user.id);
  await menu.getByRole('menuitem', { name: '禁言 24 小时', exact: true }).click();
  await peerRow.getByText('已禁言', { exact: true }).waitFor({ timeout: 20000 });
  menu = await openMemberActions(page, peerUser.user.id);
  await menu.getByRole('menuitem', { name: '解除禁言', exact: true }).click();
  await peerRow.getByText('已禁言', { exact: true }).waitFor({ state: 'detached', timeout: 20000 });

  const inviteRow = dialog.locator(`[data-contact-id="${addedUser.user.id}"]`);
  await inviteRow.waitFor({ timeout: 20000 });
  await inviteRow.click();
  const addedRow = dialog.locator(`[data-member-id="${addedUser.user.id}"]`);
  await addedRow.waitFor({ timeout: 20000 });
  menu = await openMemberActions(page, addedUser.user.id);
  await menu.getByRole('menuitem', { name: '移除成员', exact: true }).click();
  const confirmRemove = dialogWithHeading(page, '移除成员');
  await confirmRemove.waitFor();
  await confirmRemove.getByRole('button', { name: '移除成员', exact: true }).click();
  await addedRow.waitFor({ state: 'detached', timeout: 20000 });
  await dialog.getByRole('button', { name: '关闭', exact: true }).click();
  await dialog.waitFor({ state: 'detached' });
  assert.equal(await page.evaluate(() => document.activeElement?.getAttribute('aria-label') === '群信息'), true);

  await page.getByLabel('输入消息').fill('group hello');
  await page.getByRole('button', { name: '发送', exact: true }).click();
  await log.getByText('group hello', { exact: true }).waitFor({ timeout: 20000 });
  await page.locator('[data-message-id]').filter({ hasText: 'group hello' }).waitFor({ timeout: 20000 });
  await page.screenshot({ path: 'test-results/chat-ui.png' });

  await page.getByRole('button', { name: '设置', exact: true }).click();
  const settings = page.getByRole('dialog');
  await settings.waitFor();
  await settings.getByRole('button', { name: '退出登录', exact: true }).click();
  await page.getByRole('heading', { name: '登录' }).waitFor();

  const token = (await loginApi(current, password)).access_token;
  const rooms = await api('collaboration', '/v1/rooms', { headers: { authorization: `Bearer ${token}` } });
  assert.equal(rooms.items.filter(room => room.type === 'direct').length, 1);
  assert.equal(rooms.items.filter(room => room.type === 'group').length, 1);
  const group = rooms.items.find(room => room.type === 'group');
  for (const room of rooms.items) {
    assert.match(room.id, /^[1-9][0-9]{0,18}$/);
    assert.ok(BigInt(room.id) > 9007199254740991n, 'API room ID must stay an exact >2^53 Snowflake string');
  }
  const members = await api('collaboration', `/v1/rooms/${group.id}/members`, { headers: { authorization: `Bearer ${token}` } });
  assert.equal(members.items.some(member => member.user_id === addedUser.user.id), false);
  assert.deepEqual(consoleErrors, []);
});
