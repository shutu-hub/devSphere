import test from 'node:test';
import assert from 'node:assert/strict';
import {
  appEnv, launchApp, loginApi, loginUi, makeFriends, registerApi, sendApi, uniqueSuffix,
} from './chat-helpers.mjs';
import { contrast } from './contrast.mjs';
import { createFixtureGroup, fixtureScreenshotPath } from './chat-candidate-fixture.mjs';

test('real chat layout: desktop breakpoints, 390px path, contrast, targets and reduced motion', { timeout: 180000 }, async t => {
  const suffix = uniqueSuffix();
  const userA = `layouta_${suffix}`;
  const userB = `layoutb_${suffix}`;
  const password = 'layout chat password 123';
  const group = '项目讨论';
  await registerApi(userA, password, '阿泽', 'syncwave-preview://avatar/sunset');
  const b = await registerApi(userB, password, '小岚');
  const loginA = await loginApi(userA, password);
  const loginB = await loginApi(userB, password);
  await makeFriends(loginA.access_token, loginB.access_token, b.user.id);
  const room = await createFixtureGroup(loginA.access_token, group, [b.user.id]);
  const planningRoom = await createFixtureGroup(loginA.access_token, '版本发布', [b.user.id]);
  await sendApi(loginA.access_token, planningRoom.id, '测试报告已整理，等最后一轮复核。');
  await sendApi(loginA.access_token, room.id, '下午评审用的需求清单已经更新。');
  await sendApi(loginB.access_token, room.id, '收到，我会先核对两个交互细节。');
  await sendApi(loginA.access_token, room.id, '有调整就在群里同步。');
  const app = await launchApp(appEnv());
  t.after(async () => { await app.close().catch(() => {}); });
  const page = await app.firstWindow();
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  page.on('console', message => { if (message.type() === 'error') errors.push(message.text()); });
  await loginUi(page, userA, password);
  const accountAvatar = page.getByRole('img', { name: '当前用户头像', exact: true });
  const image = accountAvatar.locator('img');
  await image.waitFor();
  assert.match(await image.getAttribute('src'), /sunset-/);
  assert.ok(await image.evaluate(element => element.complete && element.naturalWidth > 0));
  await page.locator(`[data-room-id="${room.id}"]`).click();
  await page.getByRole('log', { name: '消息列表' }).getByText('有调整就在群里同步。', { exact: true }).waitFor({ timeout: 20000 });
  await page.mouse.move(0, 0);
  await page.waitForTimeout(300);

  async function resize(width, height) {
    await app.evaluate(({ BrowserWindow }, size) => {
      const window = BrowserWindow.getAllWindows()[0];
      window.setSize(...size);
    }, [width, height]);
    await page.waitForFunction(w => window.innerWidth === w, width);
    await page.waitForTimeout(300);
  }
  async function assertNoOverflow(label) {
    const overflow = await page.evaluate(() => Math.max(document.documentElement.scrollWidth, document.body.scrollWidth) > window.innerWidth);
    assert.equal(overflow, false, `${label}: no horizontal overflow`);
  }

  for (const [width, height] of [[960, 640], [1280, 800], [1440, 900]]) {
    await resize(width, height);
    await assertNoOverflow(`desktop-${width}`);
    if (width >= 1280) {
      await page.locator('[data-workspace-heading="group"]').waitFor();
      const headings = await page.locator('[data-workspace-heading]').evaluateAll(elements =>
        elements.map(element => {
          const { top, bottom, height } = element.getBoundingClientRect();
          return { top, bottom, height };
        }));
      assert.equal(headings.length, 3);
      for (const heading of headings) {
        assert.equal(heading.height, 72);
        assert.ok(Math.abs(heading.top - headings[0].top) <= 1);
        assert.ok(Math.abs(heading.bottom - headings[0].bottom) <= 1);
      }
    } else {
      const details = page.getByRole('button', { name: '群信息', exact: true });
      await details.click();
      const sheet = page.getByRole('dialog', { name: '群信息', exact: true });
      await sheet.waitFor();
      await page.keyboard.press('Escape');
      await sheet.waitFor({ state: 'hidden' });
      assert.ok(await details.evaluate(element => document.activeElement === element));
    }
    await contrast(page, `chat-${width}`);
    const ownRow = page.locator('[data-message-id]').filter({ hasText: '有调整就在群里同步。' });
    await ownRow.focus();
    await page.keyboard.press('Tab');
    const recall = ownRow.getByRole('button', { name: '撤回', exact: true });
    assert.equal(await recall.evaluate(button => document.activeElement === button), true);
    assert.equal(await recall.evaluate(button => getComputedStyle(button.parentElement).opacity), '1');
    await contrast(page, `chat-${width}-keyboard-actions`);
    await recall.evaluate(button => button.blur());
    await page.screenshot({ path: fixtureScreenshotPath(`chat-${width}.png`) });
  }
  const smallTargets = await page.evaluate(() => Array.from(document.querySelectorAll('button, [role="button"]'))
    .map(element => {
      const rect = element.getBoundingClientRect();
      const style = getComputedStyle(element);
      return { label: element.getAttribute('aria-label') || element.textContent?.trim().slice(0, 30) || '', width: rect.width, height: rect.height, visible: rect.width > 0 && rect.height > 0 && style.visibility !== 'hidden' && style.display !== 'none' };
    })
    .filter(item => item.visible && (item.width < 44 || item.height < 44)));
  assert.deepEqual(smallTargets, []);
  await page.emulateMedia({ reducedMotion: 'reduce' });
  assert.equal(await page.getByRole('button', { name: '发送', exact: true }).evaluate(element => getComputedStyle(element).transitionDuration), '0s');

  await app.evaluate(({ BrowserWindow }) => {
    const window = BrowserWindow.getAllWindows()[0];
    window.setMinimumSize(390, 640);
    window.setSize(390, 640);
  });
  await page.waitForFunction(() => window.innerWidth === 390);
  await page.getByRole('button', { name: '返回会话列表', exact: true }).click();
  await page.locator(`[data-room-id="${room.id}"]`).getByText(room.name, { exact: true }).waitFor();
  await assertNoOverflow('narrow-list');
  await contrast(page, 'chat-390-list');
  await page.screenshot({ path: fixtureScreenshotPath('chat-390-list.png') });
  await page.locator(`[data-room-id="${room.id}"]`).click();
  await page.getByRole('button', { name: '返回会话列表', exact: true }).waitFor();
  await assertNoOverflow('narrow-chat');
  await contrast(page, 'chat-390-chat');
  await page.screenshot({ path: fixtureScreenshotPath('chat-390-chat.png') });
  assert.deepEqual(errors, []);

  const fallbackApp = await launchApp(appEnv());
  t.after(async () => { await fallbackApp.close().catch(() => {}); });
  const fallbackPage = await fallbackApp.firstWindow();
  await loginUi(fallbackPage, userB, password);
  const fallbackAvatar = fallbackPage.getByRole('img', { name: '当前用户头像', exact: true });
  await fallbackAvatar.getByText('小', { exact: true }).waitFor();
  assert.equal(await fallbackAvatar.locator('img').count(), 0);
});
