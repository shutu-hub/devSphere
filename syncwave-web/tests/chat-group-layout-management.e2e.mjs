import test from 'node:test';
import assert from 'node:assert/strict';
import path from 'node:path';
import { mkdir } from 'node:fs/promises';
import {
  api, appEnv, bearer, createGroup, dialogWithHeading, launchApp, loginApi, loginUi,
  makeFriends, registerApi, uniqueSuffix,
} from './chat-helpers.mjs';

function sidebar(page) {
  return page.getByRole('complementary', { name: '群信息侧栏' });
}

function memberTile(scope, userId) {
  return scope.locator(`[data-sidebar-member-id="${userId}"]`);
}

async function setOpenPath(app, filePath) {
  await app.evaluate((_electron, value) => {
    globalThis.__filesDialog.open.length = 0;
    globalThis.__filesDialog.open.push(value);
  }, filePath);
}

async function openMemberMenu(page, scope, userId) {
  await memberTile(scope, userId).getByRole('button', { name: /^成员操作：/ }).click();
  const menu = page.getByRole('menu');
  await menu.waitFor();
  return menu;
}

async function logout(page) {
  await page.getByRole('button', { name: '设置', exact: true }).click();
  const settings = page.getByRole('dialog');
  await settings.waitFor();
  await settings.getByRole('button', { name: '退出登录', exact: true }).click();
  await page.getByRole('heading', { name: '登录' }).waitFor();
}

test('real Electron sidebar management: admin add/remove/mute, owner profile/avatar/mute-all/transfer, owner disband', { timeout: 300000 }, async t => {
  const suffix = uniqueSuffix();
  const password = 'group management password 123';
  const userAName = `mgmta_${suffix}`;
  const userBName = `mgtb_${suffix}`;
  const userCName = `mgtc_${suffix}`;
  const userEName = `mgte_${suffix}`;
  const aliceName = `Mgmt Alice ${suffix}`;
  const bobName = `Mgmt Bob ${suffix}`;
  const carolName = `Mgmt Carol ${suffix}`;
  const evanName = `Mgmt Evan ${suffix}`;
  const a = await registerApi(userAName, password, aliceName);
  const b = await registerApi(userBName, password, bobName);
  const c = await registerApi(userCName, password, carolName);
  const e = await registerApi(userEName, password, evanName);
  const loginA = await loginApi(userAName, password);
  const loginB = await loginApi(userBName, password);
  const loginC = await loginApi(userCName, password);
  const loginE = await loginApi(userEName, password);
  await makeFriends(loginA.access_token, loginB.access_token, b.user.id);
  await makeFriends(loginA.access_token, loginC.access_token, c.user.id);
  await makeFriends(loginB.access_token, loginE.access_token, e.user.id);
  const groupName = `Management ${suffix}`;
  const group = await createGroup(loginA.access_token, groupName, [b.user.id, c.user.id]);
  const groupRows = await api('collaboration', `/v1/rooms/${group.id}/members?limit=50`, {
    headers: bearer(loginA.access_token),
  });
  const bobMember = groupRows.items.find(member => member.user_id === b.user.id);
  assert.ok(bobMember);
  await api('collaboration', `/v1/rooms/${group.id}/members/${b.user.id}/role`, {
    method: 'PATCH',
    headers: bearer(loginA.access_token),
    body: JSON.stringify({ expected_epoch: bobMember.membership_epoch, role: 'admin' }),
  });
  await mkdir('test-results', { recursive: true });

  const app = await launchApp(appEnv());
  t.after(async () => { await app.close().catch(() => {}); });
  const page = await app.firstWindow();
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  page.on('console', message => { if (message.type() === 'error') errors.push(message.text()); });
  await app.evaluate(({ dialog }) => {
    const state = { open: [], save: null };
    globalThis.__filesDialog = state;
    dialog.showOpenDialog = async () => {
      const selected = state.open.shift();
      return selected ? { canceled: false, filePaths: [selected] } : { canceled: true, filePaths: [] };
    };
    dialog.showSaveDialog = async () => ({ canceled: true });
  });

  // B is an admin: no owner-only controls, but real add/remove/mute are allowed.
  await loginUi(page, userBName, password);
  await page.locator(`[data-room-id="${group.id}"]`).waitFor({ timeout: 30000 });
  await page.locator(`[data-room-id="${group.id}"]`).click();
  await page.getByRole('heading', { name: groupName, exact: true }).waitFor({ timeout: 30000 });
  let aside = sidebar(page);
  await aside.waitFor({ timeout: 30000 });
  await aside.getByRole('button', { name: '群管理', exact: true }).click();
  await memberTile(aside, c.user.id).waitFor({ timeout: 30000 });
  assert.equal(await aside.getByRole('button', { name: '解散群聊', exact: true }).count(), 0);
  assert.equal(await aside.getByRole('button', { name: '开启全员禁言', exact: true }).count(), 0);
  await aside.getByRole('button', { name: '退出群聊', exact: true }).waitFor();
  assert.equal(await aside.getByRole('button', { name: '移出', exact: true }).isDisabled(), false,
    'admin can open the remove picker');
  assert.equal(await memberTile(aside, a.user.id).getByRole('button', { name: /^成员操作：/ }).count(), 0,
    'admin cannot act on the owner');

  let menu = await openMemberMenu(page, aside, c.user.id);
  const adminActions = await menu.getByRole('menuitem').allTextContents();
  assert.ok(adminActions.includes('禁言 24 小时'));
  assert.ok(adminActions.includes('移除成员'));
  assert.equal(adminActions.includes('设为管理员'), false, 'admin cannot change admin roles');
  assert.equal(adminActions.includes('转让群主'), false, 'admin cannot transfer ownership');
  await menu.getByRole('menuitem', { name: '禁言 24 小时', exact: true }).click();
  await memberTile(aside, c.user.id).getByText('已禁言', { exact: true }).waitFor({ timeout: 30000 });
  menu = await openMemberMenu(page, aside, c.user.id);
  await menu.getByRole('menuitem', { name: '解除禁言', exact: true }).click();
  await memberTile(aside, c.user.id).getByText('已禁言', { exact: true }).waitFor({ state: 'detached', timeout: 30000 });

  await aside.getByRole('button', { name: '添加', exact: true }).click();
  await aside.getByRole('heading', { name: '邀请好友', exact: true }).waitFor({ timeout: 30000 });
  const inviteE = aside.locator(`[data-contact-id="${e.user.id}"]`);
  await inviteE.waitFor({ timeout: 30000 });
  await inviteE.click();
  await aside.getByText('已邀请好友加入群聊。', { exact: true }).waitFor({ timeout: 30000 });
  await memberTile(aside, e.user.id).waitFor({ timeout: 30000 });
  await aside.getByText('4 位成员', { exact: true }).waitFor({ timeout: 30000 });
  await aside.getByRole('button', { name: '收起', exact: true }).click();
  await aside.getByRole('button', { name: '移出', exact: true }).click();
  const removeList = aside.getByRole('list', { name: '可移出的群成员' });
  await removeList.locator(`[data-sidebar-member-id="${e.user.id}"]`).waitFor({ timeout: 30000 });
  await memberTile(aside, e.user.id).getByRole('button', { name: /^移除成员：/ }).click();
  let dialog = dialogWithHeading(page, '移除成员');
  await dialog.waitFor();
  await dialog.getByRole('button', { name: '移除成员', exact: true }).click();
  await dialog.waitFor({ state: 'detached', timeout: 30000 });
  await aside.getByText('已移除成员。', { exact: true }).waitFor({ timeout: 30000 });
  await memberTile(aside, e.user.id).waitFor({ state: 'detached', timeout: 30000 });
  await aside.getByText('3 位成员', { exact: true }).waitFor({ timeout: 30000 });
  await aside.getByRole('button', { name: '移出', exact: true }).click();
  await aside.getByRole('list', { name: '群成员头像网格' }).waitFor();
  await page.screenshot({ path: 'test-results/group-layout-admin.png' });
  await logout(page);

  // Owner A edits profile and avatar from the sidebar, then toggles mute-all.
  await loginUi(page, userAName, password);
  await page.locator(`[data-room-id="${group.id}"]`).waitFor({ timeout: 30000 });
  await page.locator(`[data-room-id="${group.id}"]`).click();
  await page.getByRole('heading', { name: groupName, exact: true }).waitFor({ timeout: 30000 });
  aside = sidebar(page);
  await aside.waitFor({ timeout: 30000 });
  await aside.getByRole('button', { name: '群管理', exact: true }).click();
  await memberTile(aside, c.user.id).waitFor({ timeout: 30000 });
  const renamed = `Management Renamed ${suffix}`;
  const announcement = `管理公告 ${suffix}`;
  await aside.getByRole('button', { name: '编辑群资料', exact: true }).click();
  await aside.getByLabel('群聊名称', { exact: true }).fill(renamed);
  await aside.getByLabel('群公告', { exact: true }).fill(announcement);
  await aside.getByRole('button', { name: '保存修改', exact: true }).click();
  await aside.getByText('群资料已保存。', { exact: true }).waitFor({ timeout: 30000 });
  await page.getByRole('heading', { name: renamed, exact: true }).waitFor({ timeout: 30000 });
  await aside.getByText(announcement, { exact: true }).waitFor({ timeout: 30000 });
  await setOpenPath(app, path.resolve('assets/icon.png'));
  await aside.getByRole('button', { name: '设置头像', exact: true }).click();
  await aside.getByText('群头像已更新。', { exact: true }).waitFor({ timeout: 30000 });
  await aside.locator(`img[alt="${renamed}的群头像"]`).first().waitFor({ timeout: 30000 });
  await aside.getByRole('button', { name: '更换头像', exact: true }).waitFor();
  await page.screenshot({ path: 'test-results/group-layout-owner-edit.png' });

  await aside.getByRole('button', { name: '开启全员禁言', exact: true }).click();
  dialog = dialogWithHeading(page, '开启全员禁言');
  await dialog.waitFor();
  await dialog.getByRole('button', { name: '开启全员禁言', exact: true }).click();
  await dialog.waitFor({ state: 'detached', timeout: 30000 });
  await aside.getByText('已开启全员禁言。', { exact: true }).waitFor({ timeout: 30000 });
  await aside.getByRole('button', { name: '关闭全员禁言', exact: true }).waitFor();
  await aside.getByRole('button', { name: '关闭全员禁言', exact: true }).click();
  dialog = dialogWithHeading(page, '关闭全员禁言');
  await dialog.waitFor();
  await dialog.getByRole('button', { name: '关闭全员禁言', exact: true }).click();
  await dialog.waitFor({ state: 'detached', timeout: 30000 });
  await aside.getByText('已关闭全员禁言。', { exact: true }).waitFor({ timeout: 30000 });

  menu = await openMemberMenu(page, aside, b.user.id);
  await menu.getByRole('menuitem', { name: '转让群主', exact: true }).click();
  dialog = dialogWithHeading(page, '转让群主');
  await dialog.waitFor();
  await dialog.getByRole('button', { name: '转让群主', exact: true }).click();
  await dialog.waitFor({ state: 'detached', timeout: 30000 });
  await aside.getByText('已转让群主。', { exact: true }).waitFor({ timeout: 30000 });
  await aside.getByRole('button', { name: '退出群聊', exact: true }).waitFor({ timeout: 30000 });
  assert.equal(await aside.getByRole('button', { name: '解散群聊', exact: true }).count(), 0);
  await logout(page);

  // B is now the owner and can disband from the persistent sidebar.
  await loginUi(page, userBName, password);
  await page.locator(`[data-room-id="${group.id}"]`).waitFor({ timeout: 30000 });
  await page.locator(`[data-room-id="${group.id}"]`).click();
  await page.getByRole('heading', { name: renamed, exact: true }).waitFor({ timeout: 30000 });
  aside = sidebar(page);
  await aside.waitFor({ timeout: 30000 });
  await aside.getByRole('button', { name: '群管理', exact: true }).click();
  await aside.getByRole('button', { name: '解散群聊', exact: true }).waitFor({ timeout: 30000 });
  await aside.getByRole('button', { name: '解散群聊', exact: true }).click();
  dialog = dialogWithHeading(page, '解散群聊');
  await dialog.waitFor();
  await dialog.getByRole('button', { name: '解散群聊', exact: true }).click();
  await dialog.waitFor({ state: 'detached', timeout: 30000 });
  await page.locator(`[data-room-id="${group.id}"]`).waitFor({ state: 'detached', timeout: 30000 });

  assert.ok(a.user.id && b.user.id);
  assert.deepEqual(errors, []);
});
