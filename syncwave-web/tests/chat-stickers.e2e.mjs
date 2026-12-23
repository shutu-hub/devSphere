import test from 'node:test';
import assert from 'node:assert/strict';
import { randomBytes } from 'node:crypto';
import path from 'node:path';
import { copyFile, mkdtemp, readFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import {
  api, appEnv, bearer, createGroup, dialogWithHeading, launchApp, loginApi, loginUi,
  makeFriends, registerApi, uniqueSuffix,
} from './chat-helpers.mjs';
import { contrast } from './contrast.mjs';

async function setOpenPath(app, filePath) {
  await app.evaluate((_electron, value) => {
    globalThis.__filesDialog.open.length = 0;
    globalThis.__filesDialog.open.push(value);
  }, filePath);
}

async function uploadStickerFile(token, bytes, filename) {
  const response = await fetch('http://127.0.0.1:17005/v1/files', {
    method: 'POST',
    headers: {
      Authorization: `Bearer ${token}`,
      'X-Syncwave-Purpose': 'sticker',
      'X-Syncwave-Filename': encodeURIComponent(filename),
      'Content-Type': 'image/png',
    },
    body: bytes,
  });
  assert.equal(response.status, 201, `sticker upload status ${response.status}`);
  return response.json();
}

async function syncFavorites(token) {
  return api('realtime', '/v1/sync?limit=50', {
    headers: { authorization: `Bearer ${token}` },
  });
}

test('real Electron stickers UI: v5 favorites, source add, own upload, favorite send, recent isolation', { timeout: 300000 }, async t => {
  const suffix = uniqueSuffix();
  const password = 'stickers ui password 123';
  const userAName = `uisticka_${suffix}`;
  const userBName = `uistickb_${suffix}`;
  const a = await registerApi(userAName, password, 'Sticker Alice');
  const b = await registerApi(userBName, password, 'Sticker Bob');
  const loginA = await loginApi(userAName, password);
  const loginB = await loginApi(userBName, password);
  await makeFriends(loginA.access_token, loginB.access_token, b.user.id);
  const group = await createGroup(loginA.access_token, `Stickers ${suffix}`, [b.user.id]);
  const temp = await mkdtemp(path.join(tmpdir(), 'syncwave-stickers-ui-'));
  const imageName = `sticker-${suffix}.png`;
  const imagePath = path.join(temp, imageName);
  await copyFile(path.resolve('assets/icon.png'), imagePath);
  const imageBytes = await readFile(imagePath);

  const source = await uploadStickerFile(loginB.access_token, imageBytes, `source-${suffix}.png`);
  assert.equal(source.content_type, 'image/png');
  const sourceAck = await api('collaboration', `/v1/rooms/${group.id}/messages`, {
    method: 'POST', headers: bearer(loginB.access_token),
    body: JSON.stringify({
      client_msg_id: randomBytes(16).toString('hex'),
      content_type: 'sticker',
      content: JSON.stringify({ file_id: source.id }),
    }),
  });
  const sourceMessageId = sourceAck.message_id;
  assert.match(sourceMessageId, /^[1-9][0-9]{0,18}$/);

  const app = await launchApp(appEnv());
  t.after(async () => { await app.close().catch(() => {}); });
  const page = await app.firstWindow();
  const consoleErrors = [];
  page.on('pageerror', error => consoleErrors.push(error.message));
  page.on('console', message => { if (message.type() === 'error') consoleErrors.push(message.text()); });
  await app.evaluate(({ dialog }) => {
    const state = { open: [], save: null };
    globalThis.__filesDialog = state;
    dialog.showOpenDialog = async () => {
      const selected = state.open.shift();
      return selected ? { canceled: false, filePaths: [selected] } : { canceled: true, filePaths: [] };
    };
    dialog.showSaveDialog = async () => ({ canceled: true });
  });

  await loginUi(page, userAName, password);
  await page.locator(`[data-room-id="${group.id}"]`).waitFor({ timeout: 30000 });
  await page.locator(`[data-room-id="${group.id}"]`).click();
  await page.getByRole('heading', { name: group.name, exact: true }).waitFor({ timeout: 20000 });
  const sourceRow = page.locator(`[data-message-id="${sourceMessageId}"]`);
  await sourceRow.waitFor({ timeout: 30000 });
  const addSource = sourceRow.getByRole('button', { name: '添加到我的表情', exact: true });
  await addSource.waitFor({ timeout: 30000 });
  const messageCountBeforeAdd = await page.locator('[data-message-id]').count();

  // Main rejects the non-whitelisted favorites list request without network.
  const forbidden = await page.evaluate(() => window.syncwave.chat.request({
    method: 'GET', path: '/v1/stickers/favorites',
  }));
  assert.equal(forbidden.ok, false);
  assert.equal(forbidden.error.code, 'invalid_request');

  await addSource.click();
  await sourceRow.getByRole('status').filter({ hasText: '已收藏' }).waitFor({ timeout: 30000 });
  assert.equal(await page.locator('[data-message-id]').count(), messageCountBeforeAdd, 'adding a favorite must not send a message');
  const metadata = await page.evaluate(fileId => window.syncwave.files.readMetadata({
    items: [{ fileId, context: { kind: 'sticker_favorite' } }],
  }), source.id);
  assert.equal(metadata.ok, true);
  assert.equal(metadata.items[0].status, 'ok');
  assert.equal(metadata.items[0].view.id, source.id);

  const trigger = page.getByRole('button', { name: '表情', exact: true });
  await trigger.click();
  let panel = page.locator('[data-slot="popover-content"]');
  await panel.waitFor();
  await panel.getByRole('tab', { name: '我的表情', exact: true }).waitFor();
  await panel.locator(`[data-sticker-file-id="${source.id}"]`).waitFor({ timeout: 30000 });
  await panel.getByRole('tab', { name: 'Emoji', exact: true }).waitFor();
  await panel.getByRole('button', { name: '添加表情', exact: true }).waitFor();
  await page.waitForTimeout(400);
  await contrast(page, 'stickers-panel');
  const shortTargets = await page.evaluate(() => Array
    .from(document.querySelectorAll('[data-slot="popover-content"] button'))
    .filter(element => element.getClientRects().length > 0)
    .map(element => ({
      label: element.getAttribute('aria-label') ?? element.textContent?.trim() ?? '',
      height: element.getBoundingClientRect().height,
    }))
    .filter(item => item.height < 43.5));
  assert.deepEqual(shortTargets, [], 'primary stickers controls are at least 44px high');
  await page.screenshot({ path: 'test-results/stickers-panel.png' });

  await setOpenPath(app, imagePath);
  await panel.getByRole('button', { name: '添加表情', exact: true }).click();
  await panel.getByText('已添加到我的表情。', { exact: true }).waitFor({ timeout: 40000 });
  await panel.locator('[data-sticker-file-id]').nth(1).waitFor({ timeout: 30000 });
  const idsAfterUpload = await panel.locator('[data-sticker-file-id]')
    .evaluateAll(elements => elements.map(element => element.getAttribute('data-sticker-file-id')));
  const ownId = idsAfterUpload.find(id => id && id !== source.id);
  assert.ok(ownId, 'uploading an image must add a second favorite without sending a message');
  assert.equal(await page.locator('[data-message-id]').count(), messageCountBeforeAdd, 'uploading to favorites must not send a message');

  const fullSync = await syncFavorites(loginA.access_token);
  assert.ok(fullSync.token.startsWith('v5.'));
  assert.deepEqual(
    new Set(fullSync.sticker_favorites.items.map(item => item.file_id)),
    new Set([source.id, ownId]),
  );

  // Send the source favorite as A (not the file owner); this exercises the
  // favorite-basis sticker send path and records a local recent entry.
  const sourceTile = panel.locator(`[data-sticker-file-id="${source.id}"]`);
  const sourceSend = sourceTile.getByRole('button', { name: /^发送收藏表情/ });
  await sourceSend.click();
  await page.waitForFunction(
    count => document.querySelectorAll('[data-message-id]').length > count,
    messageCountBeforeAdd,
    { timeout: 30000 },
  );
  assert.equal(await page.locator('[data-slot="popover-content"]').count(), 0);

  // Remove the source favorite via the confirmation Dialog; the original
  // sticker message remains visible and the action returns to "添加到我的表情".
  await trigger.click();
  panel = page.locator('[data-slot="popover-content"]');
  await panel.waitFor();
  const sourceTileAgain = panel.locator(`[data-sticker-file-id="${source.id}"]`);
  await sourceTileAgain.getByRole('button', { name: /^移除收藏表情/ }).click();
  let dialog = dialogWithHeading(page, '移除表情');
  await dialog.waitFor();
  await dialog.getByRole('button', { name: '移除', exact: true }).click();
  await dialog.waitFor({ state: 'detached', timeout: 30000 });
  await sourceRow.getByRole('button', { name: '添加到我的表情', exact: true }).waitFor({ timeout: 30000 });
  await page.waitForFunction(() => document.activeElement?.getAttribute('aria-label') === '表情');
  await trigger.click();
  panel = page.locator('[data-slot="popover-content"]');
  await panel.waitFor();
  await panel.locator(`[data-sticker-file-id="${source.id}"]`).waitFor({ state: 'detached' });
  await panel.locator(`[data-sticker-file-id="${ownId}"]`).waitFor();
  const afterRemove = await syncFavorites(loginA.access_token);
  assert.equal(afterRemove.sticker_favorites.items.some(item => item.file_id === source.id), false);
  assert.equal(afterRemove.sticker_favorites.items.some(item => item.file_id === ownId), true);

  // Local recent image remains until the user explicitly removes it, even
  // after the favorite and its read grant are gone.
  await panel.getByRole('tab', { name: '最近使用', exact: true }).click();
  const recentSource = panel.locator(`[data-sticker-file-id="${source.id}"]`);
  await recentSource.waitFor({ timeout: 20000 });
  await recentSource.getByRole('button', { name: /^移除最近使用的表情/ }).click();
  await recentSource.waitFor({ state: 'detached', timeout: 20000 });

  // Unicode search/insert is local, does not send, and is recorded locally.
  const messageCountBeforeEmoji = await page.locator('[data-message-id]').count();
  await panel.getByRole('tab', { name: 'Emoji', exact: true }).click();
  const search = panel.getByRole('searchbox', { name: '搜索表情' });
  await search.fill('笑');
  await panel.getByRole('button', { name: /^插入表情：/ }).first().click();
  await page.waitForFunction(() => document.querySelector('[data-slot="popover-content"]') === null);
  const draftValue = await page.getByLabel('输入消息').inputValue();
  assert.ok(draftValue.length > 0, 'selecting Unicode must insert into the composer');
  await page.waitForFunction(() => document.activeElement?.tagName === 'TEXTAREA');
  assert.equal(await page.locator('[data-message-id]').count(), messageCountBeforeEmoji, 'emoji selection must not send');
  await trigger.click();
  panel = page.locator('[data-slot="popover-content"]');
  await panel.waitFor();
  await panel.getByRole('tab', { name: '最近使用', exact: true }).click();
  await panel.getByRole('button', { name: /^插入表情：/ }).first().waitFor({ timeout: 20000 });
  await page.screenshot({ path: 'test-results/stickers-recent.png' });
  await page.keyboard.press('Escape');
  await panel.waitFor({ state: 'detached' });
  await page.waitForTimeout(400);
  await contrast(page, 'stickers-room');

  // Account isolation: B has no server favorites and must not see A's local
  // recent entries.
  await page.getByRole('button', { name: '设置', exact: true }).click();
  const settings = page.getByRole('dialog');
  await settings.waitFor();
  await settings.getByRole('button', { name: '退出登录', exact: true }).click();
  await page.getByRole('heading', { name: '登录' }).waitFor();
  await loginUi(page, userBName, password);
  await page.locator(`[data-room-id="${group.id}"]`).waitFor({ timeout: 30000 });
  await page.locator(`[data-room-id="${group.id}"]`).click();
  await page.getByRole('button', { name: '表情', exact: true }).click();
  panel = page.locator('[data-slot="popover-content"]');
  await panel.waitFor();
  await panel.getByText('还没有收藏表情。', { exact: true }).waitFor({ timeout: 30000 });
  await panel.getByRole('tab', { name: '最近使用', exact: true }).click();
  await panel.getByText('还没有最近使用的表情。', { exact: true }).waitFor({ timeout: 20000 });
  await page.waitForTimeout(400);
  await contrast(page, 'stickers-member-empty');
  await page.screenshot({ path: 'test-results/stickers-member-empty.png' });
  await app.evaluate(({ BrowserWindow }) => {
    BrowserWindow.getAllWindows()[0].setMinimumSize(390, 640);
    BrowserWindow.getAllWindows()[0].setSize(390, 844);
  });
  await page.waitForFunction(() => window.innerWidth === 390);
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth), true);

  assert.ok(a.user.id);
  assert.deepEqual(consoleErrors, []);
});
