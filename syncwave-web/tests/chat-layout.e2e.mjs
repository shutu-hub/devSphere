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
  const group = `Layout ${suffix}`;
  await registerApi(userA, password);
  const b = await registerApi(userB, password, 'Bob');
  const loginA = await loginApi(userA, password);
  const loginB = await loginApi(userB, password);
  await makeFriends(loginA.access_token, loginB.access_token, b.user.id);
  const room = await createFixtureGroup(loginA.access_token, group, [b.user.id]);
  await sendApi(loginA.access_token, room.id, 'first own message');
  await sendApi(loginB.access_token, room.id, 'received from Bob');
  await sendApi(loginA.access_token, room.id, 'second own message');
  const app = await launchApp(appEnv());
  t.after(async () => { await app.close().catch(() => {}); });
  const page = await app.firstWindow();
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  page.on('console', message => { if (message.type() === 'error') errors.push(message.text()); });
  await loginUi(page, userA, password);
  await page.locator(`[data-room-id="${room.id}"]`).click();
  await page.getByRole('log', { name: '消息列表' }).getByText('second own message', { exact: true }).waitFor({ timeout: 20000 });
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
    await contrast(page, `chat-${width}`);
    const ownRow = page.locator('[data-message-id]').filter({ hasText: 'second own message' });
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
});
