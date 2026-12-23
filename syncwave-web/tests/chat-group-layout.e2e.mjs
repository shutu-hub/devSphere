import test from 'node:test';
import assert from 'node:assert/strict';
import path from 'node:path';
import { mkdir, readFile } from 'node:fs/promises';
import {
  api, appEnv, bearer, createGroup, dialogWithHeading, launchApp, loginApi, loginUi,
  makeFriends, registerApi, sendApi, uniqueSuffix,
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

async function uploadFile(token, bytes, filename, purpose) {
  const response = await fetch('http://127.0.0.1:17005/v1/files', {
    method: 'POST',
    headers: {
      Authorization: `Bearer ${token}`,
      'X-Syncwave-Purpose': purpose,
      'X-Syncwave-Filename': encodeURIComponent(filename),
      'Content-Type': 'image/png',
    },
    body: bytes,
  });
  assert.equal(response.status, 201, `file upload ${purpose} status ${response.status}`);
  return response.json();
}

test('real Electron group chat layout: persistent sidebar, real members/avatar/search/add/remove/management and responsive fallback', { timeout: 420000 }, async t => {
  const suffix = uniqueSuffix();
  const password = 'group layout password 123';
  const aliceName = `Layout Alice ${suffix}`;
  const bobName = `Layout Bob ${suffix}`;
  const carolName = `Layout Carol ${suffix}`;
  const daveName = `Layout Dave ${suffix}`;
  const userAName = `layouta_${suffix}`;
  const userBName = `layoutb_${suffix}`;
  const userCName = `layoutc_${suffix}`;
  const userDName = `layoutd_${suffix}`;
  const a = await registerApi(userAName, password, aliceName);
  const b = await registerApi(userBName, password, bobName);
  const c = await registerApi(userCName, password, carolName);
  const d = await registerApi(userDName, password, daveName);
  const loginA = await loginApi(userAName, password);
  const loginB = await loginApi(userBName, password);
  const loginC = await loginApi(userCName, password);
  const loginD = await loginApi(userDName, password);
  await makeFriends(loginA.access_token, loginB.access_token, b.user.id);
  await makeFriends(loginA.access_token, loginC.access_token, c.user.id);
  await makeFriends(loginA.access_token, loginD.access_token, d.user.id);
  const groupName = `Layout Group ${suffix}`;
  const group = await createGroup(loginA.access_token, groupName, [b.user.id, c.user.id]);
  const initialMembers = await api('collaboration', `/v1/rooms/${group.id}/members?limit=50`, {
    headers: bearer(loginA.access_token),
  });
  const bMember = initialMembers.items.find(member => member.user_id === b.user.id);
  assert.ok(bMember);
  await api('collaboration', `/v1/rooms/${group.id}/members/${b.user.id}/role`, {
    method: 'PATCH',
    headers: bearer(loginA.access_token),
    body: JSON.stringify({ expected_epoch: bMember.membership_epoch, role: 'admin' }),
  });
  const iconBytes = await readFile(path.resolve('assets/icon.png'));
  const avatar = await uploadFile(loginA.access_token, iconBytes, `group-layout-${suffix}.png`, 'room_avatar');
  const detail = await api('collaboration', `/v1/rooms/${group.id}`, {
    headers: bearer(loginA.access_token),
  });
  const announcement = `布局公告 ${suffix}`;
  await api('collaboration', `/v1/rooms/${group.id}`, {
    method: 'PATCH',
    headers: bearer(loginA.access_token),
    body: JSON.stringify({
      expected_profile_version: detail.profile_version,
      announcement,
      avatar_file_id: avatar.id,
    }),
  });
  const seedText = `布局种子消息 ${suffix}`;
  await sendApi(loginB.access_token, group.id, seedText);
  await mkdir('test-results', { recursive: true });

  const app = await launchApp(appEnv());
  t.after(async () => { await app.close().catch(() => {}); });
  const page = await app.firstWindow();
  const consoleErrors = [];
  page.on('pageerror', error => consoleErrors.push(error.message));
  page.on('console', message => { if (message.type() === 'error') consoleErrors.push(message.text()); });

  await loginUi(page, userAName, password);
  await page.locator(`[data-room-id="${group.id}"]`).waitFor({ timeout: 30000 });
  await page.locator(`[data-room-id="${group.id}"]`).click();
  await page.getByRole('heading', { name: groupName, exact: true }).waitFor({ timeout: 30000 });
  const region = page.getByRole('region', { name: '与群聊的会话' });
  const chatHeader = region.locator('header');
  await chatHeader.getByText('（3）', { exact: true }).waitFor({ timeout: 30000 });
  let sidebar = page.getByRole('complementary', { name: '群信息侧栏' });
  await sidebar.waitFor({ timeout: 30000 });
  await sidebar.getByText('3 位成员', { exact: true }).waitFor({ timeout: 30000 });
  await chatHeader.locator(`img[alt="${groupName}的群头像"]`).first().waitFor({ timeout: 30000 });
  await sidebar.getByText(announcement, { exact: true }).waitFor({ timeout: 30000 });
  let memberList = sidebar.getByRole('list', { name: '群成员头像网格' });
  await memberList.locator(`[data-sidebar-member-id="${a.user.id}"]`).waitFor({ timeout: 30000 });
  await memberList.locator(`[data-sidebar-member-id="${b.user.id}"]`).waitFor({ timeout: 30000 });
  await memberList.locator(`[data-sidebar-member-id="${c.user.id}"]`).waitFor({ timeout: 30000 });
  await sidebar.getByRole('searchbox', { name: '搜索群成员' }).waitFor();
  await sidebar.getByRole('button', { name: '添加', exact: true }).waitFor();
  await sidebar.getByRole('button', { name: '关闭群信息', exact: true }).click();
  await sidebar.waitFor({ state: 'detached' });
  const groupInfo = chatHeader.getByRole('button', { name: '群信息', exact: true });
  assert.equal(await groupInfo.evaluate(button => button === document.activeElement), true);
  await groupInfo.click();
  await sidebar.getByRole('button', { name: '群管理', exact: true }).click();
  await sidebar.getByRole('button', { name: '移出', exact: true }).waitFor();
  await sidebar.getByRole('button', { name: '开启全员禁言', exact: true }).waitFor();
  await sidebar.getByRole('button', { name: '解散群聊', exact: true }).waitFor();
  assert.equal(await sidebar.getByRole('button', { name: '退出群聊', exact: true }).count(), 0,
    'owner has no exit control in sidebar');
  assert.equal(await chatHeader.locator(`img[alt="${groupName}的群头像"]`).count() > 0, true, 'real group avatar is shown');
  await page.getByRole('log', { name: '消息列表' }).getByText(seedText, { exact: true }).waitFor({ timeout: 30000 });

  // Reference-only capabilities must not be rendered as fake actions.
  for (const label of ['群二维码', '查找聊天内容', '进群需群主', '群聊备注', '我在本群的昵称', '语音通话', '视频通话', '截图']) {
    assert.equal(await sidebar.getByText(label, { exact: true }).count(), 0, `no fake capability: ${label}`);
  }

  // Member search uses the real group member data and filters the loaded page.
  const search = sidebar.getByRole('searchbox', { name: '搜索群成员' });
  await search.fill(carolName);
  await memberList.locator(`[data-sidebar-member-id="${c.user.id}"]`).waitFor({ timeout: 30000 });
  await memberList.locator(`[data-sidebar-member-id="${b.user.id}"]`).waitFor({ state: 'detached', timeout: 20000 });
  await page.screenshot({ path: 'test-results/group-layout-search.png' });
  await search.fill('');
  await memberList.locator(`[data-sidebar-member-id="${b.user.id}"]`).waitFor({ timeout: 30000 });

  // Owner member menu exposes the real G2 permission actions; execute admin role and mute round-trips.
  const carolTile = sidebar.locator(`[data-sidebar-member-id="${c.user.id}"]`);
  const carolMenuButton = carolTile.getByRole('button', { name: /^成员操作：/ });
  await carolMenuButton.click();
  let menu = page.getByRole('menu');
  await menu.waitFor();
  const actionLabels = await menu.getByRole('menuitem').allTextContents();
  for (const label of ['禁言 24 小时', '设为管理员', '转让群主', '移除成员']) {
    assert.ok(actionLabels.includes(label), `owner member action present: ${label}`);
  }
  await page.keyboard.press('Escape');
  await page.waitForFunction(() => document.activeElement?.getAttribute('aria-label')?.startsWith('成员操作：'));
  await carolMenuButton.click();
  menu = page.getByRole('menu');
  await menu.waitFor();
  await menu.getByRole('menuitem', { name: '设为管理员', exact: true }).click();
  await carolTile.getByText('管理员', { exact: true }).waitFor({ timeout: 30000 });
  await carolMenuButton.click();
  menu = page.getByRole('menu');
  await menu.waitFor();
  await menu.getByRole('menuitem', { name: '取消管理员', exact: true }).click();
  await carolTile.getByText('管理员', { exact: true }).waitFor({ state: 'detached', timeout: 30000 });
  await carolMenuButton.click();
  menu = page.getByRole('menu');
  await menu.waitFor();
  await menu.getByRole('menuitem', { name: '禁言 24 小时', exact: true }).click();
  await carolTile.getByText('已禁言', { exact: true }).waitFor({ timeout: 30000 });
  await carolMenuButton.click();
  menu = page.getByRole('menu');
  await menu.waitFor();
  await menu.getByRole('menuitem', { name: '解除禁言', exact: true }).click();
  await carolTile.getByText('已禁言', { exact: true }).waitFor({ state: 'detached', timeout: 30000 });

  // Add a real friend through the sidebar, then remove that member through the real confirm flow.
  await sidebar.getByRole('button', { name: '添加', exact: true }).click();
  await sidebar.getByRole('heading', { name: '邀请好友', exact: true }).waitFor({ timeout: 30000 });
  const inviteD = sidebar.locator(`[data-contact-id="${d.user.id}"]`);
  await inviteD.waitFor({ timeout: 30000 });
  await inviteD.click();
  await sidebar.getByText('已邀请好友加入群聊。', { exact: true }).waitFor({ timeout: 30000 });
  await memberList.locator(`[data-sidebar-member-id="${d.user.id}"]`).waitFor({ timeout: 30000 });
  await sidebar.getByText('4 位成员', { exact: true }).waitFor({ timeout: 30000 });
  await sidebar.getByRole('button', { name: '收起', exact: true }).click();
  await sidebar.getByRole('button', { name: '移出', exact: true }).click();
  let removeList = sidebar.getByRole('list', { name: '可移出的群成员' });
  await removeList.locator(`[data-sidebar-member-id="${d.user.id}"]`).waitFor({ timeout: 30000 });
  await sidebar.locator(`[data-sidebar-member-id="${d.user.id}"]`)
    .getByRole('button', { name: /^移除成员：/ }).click();
  let dialog = dialogWithHeading(page, '移除成员');
  await dialog.waitFor();
  await dialog.getByRole('button', { name: '移除成员', exact: true }).click();
  await dialog.waitFor({ state: 'detached', timeout: 30000 });
  await sidebar.getByText('已移除成员。', { exact: true }).waitFor({ timeout: 30000 });
  await memberList.locator(`[data-sidebar-member-id="${d.user.id}"]`).waitFor({ state: 'detached', timeout: 30000 });
  await sidebar.getByText('3 位成员', { exact: true }).waitFor({ timeout: 30000 });
  await sidebar.getByRole('button', { name: '移出', exact: true }).click();
  memberList = sidebar.getByRole('list', { name: '群成员头像网格' });
  await memberList.locator(`[data-sidebar-member-id="${c.user.id}"]`).waitFor({ timeout: 30000 });

  // Real composer/text message and sidebar content under the new main + sidebar row.
  const newMessage = `布局消息 ${suffix}`;
  await page.getByLabel('输入消息').fill(newMessage);
  await page.getByRole('button', { name: '发送', exact: true }).click();
  await page.getByRole('log', { name: '消息列表' }).getByText(newMessage, { exact: true }).first().waitFor({ timeout: 30000 });
  await assertNoOverflow(page, 'group-layout-1280');
  await assertTargets(page, 'group-layout-1280');
  await settledContrast(page, 'group-layout-1280');
  await page.screenshot({ path: 'test-results/group-layout-1280.png' });

  await resize(app, page, 1440, 900);
  sidebar = page.getByRole('complementary', { name: '群信息侧栏' });
  await sidebar.waitFor();
  await assertNoOverflow(page, 'group-layout-1440');
  await settledContrast(page, 'group-layout-1440');
  await page.screenshot({ path: 'test-results/group-layout-1440.png' });

  // 960px uses the existing Sheet fallback; 390px uses a full-width Sheet.
  await resize(app, page, 960, 640);
  await sidebar.waitFor({ state: 'detached', timeout: 20000 });
  await chatHeader.getByText('（3）', { exact: true }).waitFor();
  await assertNoOverflow(page, 'group-layout-960');
  await page.screenshot({ path: 'test-results/group-layout-960.png' });
  await page.getByRole('button', { name: '群信息', exact: true }).click();
  let sheet = dialogWithHeading(page, '群信息');
  await sheet.waitFor();
  await sheet.getByRole('heading', { name: '群头像', exact: true }).waitFor({ timeout: 30000 });
  await assertNoOverflow(page, 'group-layout-960-sheet');
  await page.waitForTimeout(350);
  await contrast(page, 'group-layout-960-sheet');
  await assertTargets(page, 'group-layout-960-sheet');
  await page.screenshot({ path: 'test-results/group-layout-960-sheet.png' });
  await sheet.getByRole('button', { name: '关闭', exact: true }).click();
  await sheet.waitFor({ state: 'detached' });
  await page.waitForFunction(() => document.activeElement?.getAttribute('aria-label') === '群信息');

  await resize(app, page, 390, 844);
  await assertNoOverflow(page, 'group-layout-390');
  await page.screenshot({ path: 'test-results/group-layout-390.png' });
  await page.getByRole('button', { name: '群信息', exact: true }).click();
  sheet = dialogWithHeading(page, '群信息');
  await sheet.waitFor();
  await page.waitForTimeout(300);
  const sheetBox = await sheet.boundingBox();
  assert.ok(sheetBox && sheetBox.width >= 380 && sheetBox.width <= 391, `390px Sheet is full width: ${JSON.stringify(sheetBox)}`);
  await assertNoOverflow(page, 'group-layout-390-sheet');
  await contrast(page, 'group-layout-390-sheet');
  await assertTargets(page, 'group-layout-390-sheet');
  await page.screenshot({ path: 'test-results/group-layout-390-sheet.png' });
  await sheet.getByRole('button', { name: '关闭', exact: true }).click();
  await sheet.waitFor({ state: 'detached' });
  await page.waitForFunction(() => document.activeElement?.getAttribute('aria-label') === '群信息');
  await resize(app, page, 1280, 800);
  sidebar = page.getByRole('complementary', { name: '群信息侧栏' });
  await sidebar.waitFor();

  // Ordinary member sees real disabled/permission states and can leave via the sidebar.
  await page.getByRole('button', { name: '设置', exact: true }).click();
  const settings = page.getByRole('dialog');
  await settings.waitFor();
  await settings.getByRole('button', { name: '退出登录', exact: true }).click();
  await page.getByRole('heading', { name: '登录' }).waitFor();
  await loginUi(page, userCName, password);
  await page.locator(`[data-room-id="${group.id}"]`).waitFor({ timeout: 30000 });
  await page.locator(`[data-room-id="${group.id}"]`).click();
  await page.getByRole('heading', { name: groupName, exact: true }).waitFor({ timeout: 30000 });
  sidebar = page.getByRole('complementary', { name: '群信息侧栏' });
  await sidebar.waitFor({ timeout: 30000 });
  await sidebar.locator(`[data-sidebar-member-id="${c.user.id}"]`).waitFor({ timeout: 30000 });
  await sidebar.getByRole('button', { name: '群管理', exact: true }).click();
  assert.equal(await sidebar.getByRole('button', { name: '移出', exact: true }).isDisabled(), true,
    'ordinary member remove entry is disabled');
  assert.equal(await sidebar.getByRole('button', { name: '解散群聊', exact: true }).count(), 0);
  assert.equal(await sidebar.getByRole('button', { name: '开启全员禁言', exact: true }).count(), 0);
  assert.equal(await sidebar.locator(`[data-sidebar-member-id="${a.user.id}"]`)
    .getByRole('button', { name: /^成员操作：/ }).count(), 0, 'member has no actions on the owner');
  assert.equal(await sidebar.locator(`[data-sidebar-member-id="${c.user.id}"]`)
    .getByRole('button', { name: /^成员操作：/ }).count(), 1, 'member can manage only own exit');
  await sidebar.getByRole('button', { name: '退出群聊', exact: true }).click();
  dialog = dialogWithHeading(page, '退出群聊');
  await dialog.waitFor();
  await dialog.getByRole('button', { name: '退出群聊', exact: true }).click();
  await dialog.waitFor({ state: 'detached', timeout: 30000 });
  await page.locator(`[data-room-id="${group.id}"]`).waitFor({ state: 'detached', timeout: 30000 });

  assert.ok(a.user.id);
  assert.deepEqual(consoleErrors, []);
});
