import test from 'node:test';
import assert from 'node:assert/strict';
import {
  appEnv, dialogWithHeading, launchApp, loginApi, loginUi, makeFriends, openMemberActions, registerApi,
  uniqueSuffix,
} from './chat-helpers.mjs';

test('real Electron G2 group management: profile, invite, roles, mute, mute-all, transfer, disband', { timeout: 480000 }, async t => {
  const suffix = uniqueSuffix();
  const userA = `gpa_${suffix}`;
  const userB = `gpb_${suffix}`;
  const userC = `gpc_${suffix}`;
  const password = 'g2 groups password 123';
  const groupName = `Ops ${suffix}`;
  const renamed = `Ops2 ${suffix}`;
  await registerApi(userA, password, 'Alice');
  const b = await registerApi(userB, password, 'Bob');
  const c = await registerApi(userC, password, 'Carol');
  const loginA = await loginApi(userA, password);
  const loginB = await loginApi(userB, password);
  const loginC = await loginApi(userC, password);
  await makeFriends(loginA.access_token, loginB.access_token, b.user.id);
  await makeFriends(loginA.access_token, loginC.access_token, c.user.id);
  await makeFriends(loginB.access_token, loginC.access_token, c.user.id);

  const appA = await launchApp(appEnv(), { groupInfoSheet: true });
  const appB = await launchApp(appEnv(), { groupInfoSheet: true });
  const appC = await launchApp(appEnv(), { groupInfoSheet: true });
  t.after(async () => {
    await Promise.all([appA.close().catch(() => {}), appB.close().catch(() => {}), appC.close().catch(() => {})]);
  });
  const pageA = await appA.firstWindow();
  const pageB = await appB.firstWindow();
  const pageC = await appC.firstWindow();
  const errors = [];
  for (const [name, page] of [['A', pageA], ['B', pageB], ['C', pageC]]) {
    page.on('pageerror', error => errors.push(`${name}: ${error.message}`));
    page.on('console', message => { if (message.type() === 'error') errors.push(`${name}: ${message.text()}`); });
  }
  await loginUi(pageA, userA, password);
  await loginUi(pageB, userB, password);
  await loginUi(pageC, userC, password);

  // Owner A creates a real group from friends (B selected; C invited later).
  await pageA.getByRole('button', { name: '新建会话', exact: true }).first().click();
  const createDialog = dialogWithHeading(pageA, '新建会话');
  await createDialog.waitFor();
  await createDialog.getByRole('button', { name: '群聊', exact: true }).click();
  await createDialog.getByLabel('群聊名称').fill(groupName);
  await createDialog.locator(`[data-contact-id="${b.user.id}"]`).click();
  await createDialog.getByRole('button', { name: '创建群聊', exact: true }).click();
  await createDialog.waitFor({ state: 'detached' });
  await pageA.getByRole('heading', { name: groupName, exact: true }).waitFor({ timeout: 20000 });
  await pageB.getByText(groupName, { exact: true }).first().waitFor({ timeout: 45000 });

  await pageA.getByRole('button', { name: '群信息', exact: true }).click();
  let sheetA = dialogWithHeading(pageA, '群信息');
  await sheetA.waitFor();
  assert.equal(await sheetA.getByRole('button', { name: '退出群聊', exact: true }).count(), 0,
    'owner has no exit path');
  await sheetA.getByText('群主需先转让群主或解散群聊后才能退出。', { exact: true }).waitFor();

  await sheetA.getByRole('button', { name: '编辑群资料', exact: true }).click();
  await sheetA.getByLabel('群聊名称', { exact: true }).fill(renamed);
  await sheetA.getByLabel('群公告', { exact: true }).fill('本周五发布');
  await sheetA.getByRole('button', { name: '保存修改', exact: true }).click();
  await sheetA.getByText('群资料已保存。', { exact: true }).waitFor({ timeout: 30000 });

  const inviteC = sheetA.locator(`[data-contact-id="${c.user.id}"]`);
  await inviteC.waitFor({ timeout: 20000 });
  await inviteC.click();
  await sheetA.locator(`[data-member-id="${c.user.id}"]`).waitFor({ timeout: 30000 });

  let menu = await openMemberActions(pageA, b.user.id);
  await menu.getByRole('menuitem', { name: '设为管理员', exact: true }).click();
  await sheetA.locator(`[data-member-id="${b.user.id}"]`).getByText('管理员', { exact: true }).waitFor({ timeout: 30000 });
  await sheetA.getByRole('button', { name: '关闭', exact: true }).click();
  await sheetA.waitFor({ state: 'detached' });
  await pageA.getByRole('heading', { name: renamed, exact: true }).waitFor({ timeout: 20000 });

  // B converges through sync to admin, then has only admin powers.
  await pageB.reload();
  await pageB.getByRole('heading', { name: '消息', exact: true }).waitFor({ timeout: 30000 });
  await pageB.getByRole('button', { name: new RegExp(renamed) }).waitFor({ timeout: 30000 });
  await pageB.getByRole('button', { name: new RegExp(renamed) }).click();
  await pageB.getByRole('button', { name: '群信息', exact: true }).click();
  const sheetB = dialogWithHeading(pageB, '群信息');
  await sheetB.waitFor();
  await sheetB.getByRole('button', { name: '编辑群资料', exact: true }).waitFor({ timeout: 20000 });
  assert.equal(await sheetB.getByRole('button', { name: '开启全员禁言', exact: true }).count(), 0);
  assert.equal(await sheetB.getByRole('button', { name: '解散群聊', exact: true }).count(), 0);
  await sheetB.locator(`[data-member-id="${c.user.id}"]`).waitFor({ timeout: 20000 });
  menu = await openMemberActions(pageB, c.user.id);
  assert.equal(await menu.getByRole('menuitem', { name: '设为管理员', exact: true }).count(), 0);
  assert.equal(await menu.getByRole('menuitem', { name: '转让群主', exact: true }).count(), 0);
  await menu.getByRole('menuitem', { name: '禁言 24 小时', exact: true }).click();
  const rowCInB = sheetB.locator(`[data-member-id="${c.user.id}"]`);
  await rowCInB.getByText('已禁言', { exact: true }).waitFor({ timeout: 30000 });
  menu = await openMemberActions(pageB, c.user.id);
  await menu.getByRole('menuitem', { name: '解除禁言', exact: true }).click();
  await rowCInB.getByText('已禁言', { exact: true }).waitFor({ state: 'detached', timeout: 30000 });
  await sheetB.getByRole('button', { name: '关闭', exact: true }).click();
  await sheetB.waitFor({ state: 'detached' });

  // C converges via reload after being invited.
  await pageC.reload();
  await pageC.getByRole('heading', { name: '消息', exact: true }).waitFor({ timeout: 30000 });
  await pageC.getByRole('button', { name: new RegExp(renamed) }).waitFor({ timeout: 30000 });
  await pageC.getByRole('button', { name: new RegExp(renamed) }).click();
  await pageC.getByLabel('输入消息').waitFor({ timeout: 20000 });

  // Owner toggles all-member mute; member C is disabled, owner/admin remain able to send.
  await pageA.getByRole('button', { name: '群信息', exact: true }).click();
  sheetA = dialogWithHeading(pageA, '群信息');
  await sheetA.waitFor();
  await sheetA.getByRole('button', { name: '开启全员禁言', exact: true }).click();
  const enableMuteAll = dialogWithHeading(pageA, '开启全员禁言');
  await enableMuteAll.waitFor();
  await enableMuteAll.getByRole('button', { name: '开启全员禁言', exact: true }).click();
  await sheetA.getByText('已开启全员禁言。', { exact: true }).waitFor({ timeout: 30000 });
  await sheetA.getByRole('button', { name: '关闭', exact: true }).click();
  await sheetA.waitFor({ state: 'detached' });
  assert.equal(await pageA.getByLabel('输入消息').isDisabled(), false);

  await pageB.reload();
  await pageB.getByRole('heading', { name: '消息', exact: true }).waitFor({ timeout: 30000 });
  await pageB.getByRole('button', { name: new RegExp(renamed) }).click();
  assert.equal(await pageB.getByLabel('输入消息').isDisabled(), false);
  await pageB.getByLabel('输入消息').fill('admin speaking');
  await pageB.getByRole('button', { name: '发送', exact: true }).click();
  await pageC.getByRole('log', { name: '消息列表' }).getByText('admin speaking', { exact: true }).waitFor({ timeout: 20000 });

  await pageC.reload();
  await pageC.getByRole('heading', { name: '消息', exact: true }).waitFor({ timeout: 30000 });
  await pageC.getByRole('button', { name: new RegExp(renamed) }).click();
  await pageC.getByText('全员禁言中，暂时无法发送消息。', { exact: true }).waitFor({ timeout: 30000 });
  assert.equal(await pageC.getByLabel('输入消息').isDisabled(), true);
  await pageC.getByRole('button', { name: '群信息', exact: true }).click();
  const sheetC = dialogWithHeading(pageC, '群信息');
  await sheetC.waitFor();
  assert.equal(await sheetC.getByRole('button', { name: '编辑群资料', exact: true }).count(), 0);
  assert.equal(await sheetC.getByRole('button', { name: '开启全员禁言', exact: true }).count(), 0);
  assert.equal(await sheetC.getByRole('button', { name: '解散群聊', exact: true }).count(), 0);
  await sheetC.getByRole('button', { name: '退出群聊', exact: true }).waitFor();
  await sheetC.getByRole('button', { name: '关闭', exact: true }).click();
  await sheetC.waitFor({ state: 'detached' });

  await pageA.getByRole('button', { name: '群信息', exact: true }).click();
  sheetA = dialogWithHeading(pageA, '群信息');
  await sheetA.waitFor();
  await sheetA.getByRole('button', { name: '关闭全员禁言', exact: true }).click();
  const disableMuteAll = dialogWithHeading(pageA, '关闭全员禁言');
  await disableMuteAll.waitFor();
  await disableMuteAll.getByRole('button', { name: '关闭全员禁言', exact: true }).click();
  await sheetA.getByText('已关闭全员禁言。', { exact: true }).waitFor({ timeout: 30000 });
  await sheetA.getByRole('button', { name: '关闭', exact: true }).click();
  await sheetA.waitFor({ state: 'detached' });

  // C refreshes through a real post-action sync round instead of a fake local unlock.
  await pageC.getByRole('button', { name: '刷新状态', exact: true }).click();
  await pageC.getByText('全员禁言中，暂时无法发送消息。', { exact: true }).waitFor({ state: 'detached', timeout: 30000 });
  assert.equal(await pageC.getByLabel('输入消息').isDisabled(), false);

  await pageA.getByLabel('输入消息').fill('owner speaking');
  await pageA.getByRole('button', { name: '发送', exact: true }).click();
  await pageB.getByRole('log', { name: '消息列表' }).getByText('owner speaking', { exact: true }).waitFor({ timeout: 20000 });
  await pageC.getByRole('log', { name: '消息列表' }).getByText('owner speaking', { exact: true }).waitFor({ timeout: 20000 });

  // Owner transfer only via the owner menu, with confirmation.
  await pageA.getByRole('button', { name: '群信息', exact: true }).click();
  sheetA = dialogWithHeading(pageA, '群信息');
  await sheetA.waitFor();
  menu = await openMemberActions(pageA, b.user.id);
  await menu.getByRole('menuitem', { name: '转让群主', exact: true }).click();
  const transfer = dialogWithHeading(pageA, '转让群主');
  await transfer.waitFor();
  await transfer.getByRole('button', { name: '转让群主', exact: true }).click();
  await sheetA.getByText('已转让群主。', { exact: true }).waitFor({ timeout: 30000 });
  assert.equal(await sheetA.getByRole('button', { name: '编辑群资料', exact: true }).count(), 0);
  assert.equal(await sheetA.getByRole('button', { name: '解散群聊', exact: true }).count(), 0);
  await sheetA.getByRole('button', { name: '退出群聊', exact: true }).waitFor();
  await sheetA.getByRole('button', { name: '关闭', exact: true }).click();
  await sheetA.waitFor({ state: 'detached' });

  // New owner B converges through sync and can disband.
  await pageB.reload();
  await pageB.getByRole('heading', { name: '消息', exact: true }).waitFor({ timeout: 30000 });
  await pageB.getByRole('button', { name: new RegExp(renamed) }).click();
  await pageB.getByRole('button', { name: '群信息', exact: true }).click();
  const sheetBOwner = dialogWithHeading(pageB, '群信息');
  await sheetBOwner.waitFor();
  await sheetBOwner.getByRole('button', { name: '解散群聊', exact: true }).waitFor({ timeout: 30000 });
  assert.equal(await sheetBOwner.getByRole('button', { name: '退出群聊', exact: true }).count(), 0);
  await sheetBOwner.getByRole('button', { name: '解散群聊', exact: true }).click();
  const disband = dialogWithHeading(pageB, '解散群聊');
  await disband.waitFor();
  await disband.getByRole('button', { name: '解散群聊', exact: true }).click();
  await pageB.getByRole('button', { name: new RegExp(renamed) }).waitFor({ state: 'detached', timeout: 30000 });

  await pageA.reload();
  await pageA.getByRole('heading', { name: '消息', exact: true }).waitFor({ timeout: 30000 });
  await pageA.waitForTimeout(1000);
  assert.equal(await pageA.getByRole('button', { name: new RegExp(renamed) }).count(), 0);
  await pageC.reload();
  await pageC.getByRole('heading', { name: '消息', exact: true }).waitFor({ timeout: 30000 });
  await pageC.waitForTimeout(1000);
  assert.equal(await pageC.getByRole('button', { name: new RegExp(renamed) }).count(), 0);
  assert.deepEqual(errors, []);
});
