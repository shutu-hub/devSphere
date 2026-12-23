import test from 'node:test';
import assert from 'node:assert/strict';
import {
  appEnv, dialogWithHeading, launchApp, loginApi, loginUi, makeFriends, openMemberActions, registerApi, services, uniqueSuffix,
} from './chat-helpers.mjs';
import { createFixtureGroup, fixtureScreenshotPath, usesPackedCandidate } from './chat-candidate-fixture.mjs';
import { contrast } from './contrast.mjs';

test('real two-Gateway chat: unread/read, recall, mute, member leave and cross-node delivery', { timeout: 300000 }, async t => {
  const suffix = uniqueSuffix();
  const userA = `twoa_${suffix}`;
  const userB = `twob_${suffix}`;
  const password = 'two node chat password 123';
  const groupName = `Cross Node ${suffix}`;
  const a = await registerApi(userA, password, 'Alice');
  const b = await registerApi(userB, password, 'Bob');
  const loginA = await loginApi(userA, password);
  const loginB = await loginApi(userB, password);
  await makeFriends(loginA.access_token, loginB.access_token, b.user.id);
  const testRoom = usesPackedCandidate ? await createFixtureGroup(loginA.access_token, groupName, [b.user.id]) : null;
  const group = testRoom?.name ?? groupName;
  const appA = await launchApp(appEnv(), { groupInfoSheet: true });
  const appB = await launchApp(appEnv({ SYNCWAVE_REALTIME_ENDPOINT: services.realtimeB }), { groupInfoSheet: true });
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

  if (testRoom) {
    await pageA.locator(`[data-room-id="${testRoom.id}"]`).click();
  } else {
    await pageA.getByRole('button', { name: '新建会话', exact: true }).first().click();
    const dialog = dialogWithHeading(pageA, '新建会话');
    await dialog.waitFor();
    await dialog.getByRole('button', { name: '群聊', exact: true }).click();
    await dialog.getByLabel('群聊名称').fill(group);
    const friendRow = dialog.locator(`[data-contact-id="${b.user.id}"]`);
    await friendRow.waitFor({ timeout: 20000 });
    await friendRow.click();
    await dialog.getByRole('button', { name: '创建群聊', exact: true }).click();
    await dialog.waitFor({ state: 'detached' });
  }
  await pageA.getByRole('heading', { name: group, exact: true }).waitFor({ timeout: 20000 });

  await pageB.getByText(group, { exact: true }).first().waitFor({ timeout: 45000 });
  await pageA.getByLabel('输入消息').fill('unread ping');
  await pageA.getByRole('button', { name: '发送', exact: true }).click();
  await pageB.getByRole('img', { name: '有未读消息' }).waitFor({ timeout: 20000 });
  await pageB.getByRole('button', { name: new RegExp(group) }).click();
  await pageB.getByRole('heading', { name: group, exact: true }).waitFor({ timeout: 20000 });
  await pageB.getByRole('img', { name: '有未读消息' }).waitFor({ state: 'detached', timeout: 20000 });
  const logB = pageB.getByRole('log', { name: '消息列表' });
  await logB.getByText('unread ping', { exact: true }).waitFor({ timeout: 20000 });
  const logA = pageA.getByRole('log', { name: '消息列表' });

  await pageA.getByLabel('输入消息').fill('recall me');
  await pageA.getByRole('button', { name: '发送', exact: true }).click();
  await logB.getByText('recall me', { exact: true }).waitFor({ timeout: 20000 });
  await pageA.locator('[data-message-id]').filter({ hasText: 'recall me' })
    .getByRole('button', { name: '撤回', exact: true }).click();
  await logB.getByText('消息已撤回', { exact: true }).waitFor({ timeout: 20000 });

  await pageA.getByRole('button', { name: '群信息', exact: true }).click();
  let sheet = dialogWithHeading(pageA, '群信息');
  await sheet.waitFor();
  const rowB = sheet.locator(`[data-member-id="${b.user.id}"]`);
  await rowB.waitFor({ timeout: 20000 });
  let menu = await openMemberActions(pageA, b.user.id);
  await menu.getByRole('menuitem', { name: '禁言 24 小时', exact: true }).click();
  await rowB.getByText('已禁言', { exact: true }).waitFor({ timeout: 20000 });
  await sheet.getByRole('button', { name: '关闭', exact: true }).click();
  await sheet.waitFor({ state: 'detached' });

  await pageB.getByLabel('输入消息').fill('muted hello');
  await pageB.getByRole('button', { name: '发送', exact: true }).click();
  await logB.getByText('发送失败', { exact: true }).waitFor({ timeout: 20000 });
  await logB.getByText('你已被禁言，暂时无法发送消息。', { exact: true }).waitFor({ timeout: 20000 });
  await pageB.waitForTimeout(300);
  await contrast(pageB, 'state-muted-error');
  await pageB.screenshot({ path: fixtureScreenshotPath('chat-muted-error.png') });
  await pageB.waitForTimeout(1500);
  assert.equal((await logA.innerText()).includes('muted hello'), false);

  await pageA.getByRole('button', { name: '群信息', exact: true }).click();
  sheet = dialogWithHeading(pageA, '群信息');
  await sheet.waitFor();
  const rowBAfter = sheet.locator(`[data-member-id="${b.user.id}"]`);
  await rowBAfter.waitFor({ timeout: 20000 });
  menu = await openMemberActions(pageA, b.user.id);
  await menu.getByRole('menuitem', { name: '解除禁言', exact: true }).click();
  await rowBAfter.getByText('已禁言', { exact: true }).waitFor({ state: 'detached', timeout: 20000 });
  await sheet.getByRole('button', { name: '关闭', exact: true }).click();
  await sheet.waitFor({ state: 'detached' });

  // B has no realtime mute event; explicitly refresh the authoritative room state.
  for (let attempt = 0; attempt < 8; attempt += 1) {
    const composer = pageB.getByLabel('输入消息');
    if (await composer.isEnabled()) break;
    const refresh = pageB.getByRole('button', { name: '刷新状态', exact: true });
    if (await refresh.count()) await refresh.click();
    await pageB.waitForTimeout(600);
  }
  await pageB.waitForFunction(() => {
    const input = document.querySelector('textarea[aria-label="输入消息"]');
    return input && !input.disabled;
  }, { timeout: 20000 });

  await logB.getByRole('button', { name: '移除', exact: true }).click();
  await logB.getByText('muted hello', { exact: true }).waitFor({ state: 'detached', timeout: 20000 });
  await pageB.getByLabel('输入消息').fill('B back');
  await pageB.getByRole('button', { name: '发送', exact: true }).click();
  await logA.getByText('B back', { exact: true }).waitFor({ timeout: 20000 });
  await pageA.screenshot({ path: fixtureScreenshotPath('chat-two-node-a.png') });
  await pageB.screenshot({ path: fixtureScreenshotPath('chat-two-node-b.png') });

  await pageB.getByRole('button', { name: '群信息', exact: true }).click();
  const sheetB = dialogWithHeading(pageB, '群信息');
  await sheetB.waitFor();
  await sheetB.getByRole('button', { name: '退出群聊', exact: true }).click();
  const confirmExit = dialogWithHeading(pageB, '退出群聊');
  await confirmExit.waitFor();
  await confirmExit.getByRole('button', { name: '退出群聊', exact: true }).click();
  await pageB.waitForFunction(name => !document.body.innerText.includes(name), group, { timeout: 30000 });

  await pageA.getByRole('button', { name: '群信息', exact: true }).click();
  const sheetA = dialogWithHeading(pageA, '群信息');
  await sheetA.waitFor();
  await pageA.waitForFunction(({ ownerId, memberId }) => {
    return Boolean(document.querySelector(`[data-member-id="${ownerId}"]`)) &&
      !document.querySelector(`[data-member-id="${memberId}"]`);
  }, { ownerId: a.user.id, memberId: b.user.id }, { timeout: 20000 });
  await sheetA.getByRole('button', { name: '关闭', exact: true }).click();
  await sheetA.waitFor({ state: 'detached' });
  assert.deepEqual(errors, []);
});
