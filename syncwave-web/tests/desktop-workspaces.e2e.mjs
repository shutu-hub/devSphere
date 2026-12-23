import assert from 'node:assert/strict';
import { mkdir } from 'node:fs/promises';
import path from 'node:path';
import test from 'node:test';
import {
  appEnv, bearer, createGroup, launchApp, loginApi, loginUi, makeFriends, registerApi, uniqueSuffix,
} from './chat-helpers.mjs';
import { contrast } from './contrast.mjs';

async function resize(app, page, width, height) {
  await app.evaluate(({ BrowserWindow }, size) => {
    const window = BrowserWindow.getAllWindows()[0];
    window.setMinimumSize(390, 400);
    window.setContentSize(...size);
  }, [width, height]);
  await page.waitForFunction(size => innerWidth === size[0] && innerHeight === size[1], [width, height]);
}

async function assertViewportFits(page, label) {
  const viewport = await page.evaluate(() => ({
    width: innerWidth, height: innerHeight,
    scrollWidth: document.documentElement.scrollWidth, scrollHeight: document.documentElement.scrollHeight,
  }));
  assert.equal(viewport.scrollWidth, viewport.width, label + ': no horizontal overflow');
  assert.equal(viewport.scrollHeight, viewport.height, label + ': application shell stays in the viewport');
}

test('desktop workspaces keep content and controls usable across widths', { timeout: 180_000 }, async t => {
  const suffix = uniqueSuffix();
  const password = 'desktop layout preview 123';
  const username = 'desktopowner_' + suffix;
  const contactName = '设计组 小岚';
  await registerApi(username, password, '同频预览', 'syncwave-preview://avatar/sunset');
  const friend = await registerApi('desktopfriend_' + suffix, password, contactName, 'syncwave-preview://avatar/portrait');
  const owner = await loginApi(username, password);
  const member = await loginApi(friend.user.username, password);
  await makeFriends(owner.access_token, member.access_token, friend.user.id);
  const group = await createGroup(owner.access_token, '周末小队', [friend.user.id]);
  const momentText = '周末走过熟悉的街道，记下沿途的光。' + suffix;
  const post = await fetch('http://127.0.0.1:17006/v1/moments', {
    method: 'POST',
    headers: bearer(owner.access_token),
    body: JSON.stringify({ client_moment_id: 'desktop-' + suffix, content: momentText, media: [], visibility: 'friends' }),
  });
  assert.equal(post.status, 201);

  const dir = path.resolve(process.env.SYNCWAVE_DESKTOP_EVIDENCE ?? 'test-results');
  await mkdir(dir, { recursive: true });
  const app = await launchApp(appEnv());
  t.after(() => app.close());
  const page = await app.firstWindow();
  const rendererErrors = [];
  page.on('pageerror', error => rendererErrors.push(error.message));
  const capture = name => page.screenshot({ path: path.join(dir, name + '.png'), animations: 'disabled' });

  await resize(app, page, 1280, 800);
  await page.getByRole('heading', { name: '登录', exact: true }).waitFor();
  await assertViewportFits(page, 'login');
  await capture('login');
  await loginUi(page, username, password);
  const nav = page.getByRole('navigation', { name: '主导航', exact: true });
  const avatar = nav.getByRole('img', { name: '当前用户头像', exact: true }).locator('img');
  await avatar.waitFor();
  assert.ok((await avatar.getAttribute('src')).includes('sunset-'));
  for (const label of ['消息', '通讯录', '朋友圈', '设置']) {
    const icon = nav.getByRole('button', { name: label, exact: true });
    assert.equal(await icon.getAttribute('title'), label);
    assert.equal((await icon.textContent()).trim(), '');
  }

  await resize(app, page, 1534, 975);
  const room = page.locator('[data-room-id="' + group.id + '"]');
  await room.click({ timeout: 30_000 });
  const sidebar = page.getByRole('complementary', { name: '群信息侧栏' });
  await sidebar.getByRole('searchbox', { name: '搜索群成员' }).waitFor();
  assert.ok(Math.abs((await sidebar.boundingBox()).x - 1145) <= 2, 'reference sidebar starts at the expected boundary');
  const chatHeader = page.getByRole('region', { name: '与群聊的会话' }).locator('header');
  const headerBounds = await chatHeader.boundingBox();
  assert.ok(Math.abs(headerBounds.y + headerBounds.height - 145) <= 2, 'reference chat header keeps its separator');
  await assertViewportFits(page, 'chat and sidebar');
  await page.mouse.move(200, 24);
  await capture('chat-and-group');

  await resize(app, page, 960, 640);
  await sidebar.waitFor({ state: 'detached' });
  const groupInfo = page.getByRole('button', { name: '群信息', exact: true });
  await groupInfo.click();
  await page.getByRole('dialog').getByRole('heading', { name: '群信息', exact: true }).waitFor();
  await capture('group-sheet-960');
  await page.getByRole('button', { name: '关闭群信息', exact: true }).click();
  await page.waitForFunction(() => document.activeElement?.getAttribute('aria-label') === '群信息');

  await resize(app, page, 1440, 900);
  await page.getByRole('button', { name: '通讯录', exact: true }).click();
  const directory = page.getByRole('list', { name: '好友列表', exact: true });
  const contact = directory.locator('[data-contact-id="' + friend.user.id + '"]');
  await contact.click();
  const send = page.getByRole('button', { name: '发消息', exact: true });
  await send.waitFor();
  assert.equal(await contact.getAttribute('aria-current'), 'true');
  assert.ok(await directory.isVisible());
  const selectedControls = [
    nav.getByRole('button', { name: '通讯录', exact: true }),
    page.getByRole('button', { name: /^我的好友/ }),
    contact,
  ];
  await page.mouse.move(200, 24);
  for (const control of selectedControls) {
    const selection = await control.evaluate(element => {
      const css = getComputedStyle(element);
      return { background: css.backgroundColor, border: css.borderColor };
    });
    assert.equal(selection.background, 'rgba(0, 0, 0, 0)');
    assert.notEqual(selection.border, 'rgba(0, 0, 0, 0)');
  }
  const search = page.getByRole('searchbox', { name: '搜索联系人' });
  assert.equal(await search.evaluate(element => getComputedStyle(element).backgroundColor), 'rgba(0, 0, 0, 0)');
  await assertViewportFits(page, 'wide contacts');
  await capture('contacts-wide');
  await contrast(page, 'wide contacts');
  await search.focus();
  assert.notEqual(await search.evaluate(element => getComputedStyle(element).boxShadow), 'none');
  const more = page.getByRole('button', { name: '更多联系人操作' });
  const menu = page.getByRole('menu');
  const privacyDialog = page.getByRole('dialog', { name: '朋友圈权限' });
  assert.equal(await menu.count(), 0);
  assert.equal(await page.getByRole('switch').count(), 0);
  await more.press('Enter');
  await menu.getByRole('menuitem').first().waitFor();
  assert.deepEqual(await menu.getByRole('menuitem').allTextContents(), ['编辑备注', '朋友圈权限', '解除好友', '加入黑名单']);
  await capture('contacts-menu');
  await contrast(page, 'contacts menu');
  await page.keyboard.press('Escape');
  await menu.waitFor({ state: 'detached' });
  await page.waitForFunction(() => document.activeElement?.getAttribute('aria-label') === '更多联系人操作');
  await resize(app, page, 390, 640);
  await directory.waitFor({ state: 'hidden' });
  await send.waitFor();
  await assertViewportFits(page, 'narrow contact profile');
  await capture('contact-profile-390');
  await more.press('Enter');
  await page.waitForFunction(() => document.activeElement?.textContent === '编辑备注');
  await page.keyboard.press('ArrowDown');
  await page.waitForFunction(() => document.activeElement?.textContent === '朋友圈权限');
  await page.keyboard.press('Enter');
  await privacyDialog.getByRole('switch').last().waitFor();
  assert.ok(await privacyDialog.evaluate(dialog => dialog.contains(document.activeElement)));
  await assertViewportFits(page, 'narrow privacy dialog');
  await capture('contact-privacy-390');
  await contrast(page, 'narrow privacy dialog');
  await page.keyboard.press('Escape');
  await privacyDialog.waitFor({ state: 'detached' });
  await page.waitForFunction(() => document.activeElement?.getAttribute('aria-label') === '更多联系人操作');
  await page.getByRole('button', { name: '返回通讯录', exact: true }).click();
  await directory.waitFor();

  await resize(app, page, 1280, 800);
  await page.getByRole('button', { name: '设置', exact: true }).click();
  const settings = page.getByRole('dialog', { name: '设置', exact: true });
  assert.equal(await settings.locator('#endpoint-identity').getAttribute('readonly'), '');
  await settings.getByRole('button', { name: '检查身份服务', exact: true }).click();
  await settings.locator('[data-service=identity][data-state=ok]').waitFor();
  await capture('settings');
  await resize(app, page, 390, 640);
  const closeSettings = settings.getByRole('button', { name: '知道了', exact: true });
  // The host reports the new viewport size before Chromium refreshes dvh in the open dialog.
  await page.waitForFunction(button => {
    const rect = button.getBoundingClientRect();
    return rect.top >= 0 && rect.bottom <= innerHeight;
  }, await closeSettings.elementHandle());
  await assertViewportFits(page, 'narrow settings');
  await capture('settings-390');
  await closeSettings.click();

  await resize(app, page, 1280, 800);
  await page.getByRole('button', { name: '朋友圈', exact: true }).click();
  await page.getByText(momentText, { exact: true }).waitFor();
  await assertViewportFits(page, 'Moments feed');
  await capture('moments');
  await page.getByRole('button', { name: '我的朋友圈', exact: true }).click();
  await page.getByRole('region', { name: '用户资料' }).getByText('同频预览', { exact: true }).waitFor();
  await capture('moments-profile');
  assert.deepEqual(rendererErrors, []);
});
