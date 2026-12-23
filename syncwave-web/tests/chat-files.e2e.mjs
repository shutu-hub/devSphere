import test from 'node:test';
import assert from 'node:assert/strict';
import path from 'node:path';
import { copyFile, mkdir, mkdtemp, readFile, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import {
  api, appEnv, bearer, createGroup, dialogWithHeading, launchApp, loginApi, loginUi,
  makeFriends, registerApi, uniqueSuffix,
} from './chat-helpers.mjs';
import { contrast } from './contrast.mjs';

async function settledContrast(page, label) {
  await page.waitForTimeout(350);
  await contrast(page, label);
}

async function setOpenPath(app, filePath) {
  await app.evaluate((_electron, value) => {
    globalThis.__filesDialog.open.length = 0;
    globalThis.__filesDialog.open.push(value);
  }, filePath);
}

async function setSavePath(app, filePath) {
  await app.evaluate((_electron, value) => {
    globalThis.__filesDialog.save = value;
  }, filePath);
}

test('real Electron Files UI: attachments, image/file/sticker messages, preview/save, recall, group avatar and member readonly', { timeout: 300000 }, async t => {
  const suffix = uniqueSuffix();
  const password = 'files ui password 123';
  const userAName = `uifilesa_${suffix}`;
  const userBName = `uifilesb_${suffix}`;
  const a = await registerApi(userAName, password, 'Files Alice');
  const b = await registerApi(userBName, password, 'Files Bob');
  const loginA = await loginApi(userAName, password);
  const loginB = await loginApi(userBName, password);
  await makeFriends(loginA.access_token, loginB.access_token, b.user.id);
  const groupName = `Files Group ${suffix}`;
  const group = await createGroup(loginA.access_token, groupName, [b.user.id]);

  const temp = await mkdtemp(path.join(tmpdir(), 'syncwave-files-ui-'));
  const imageName = `picture-${suffix}.png`;
  const fileName = `note-${suffix}.txt`;
  const imagePath = path.join(temp, imageName);
  const filePath = path.join(temp, fileName);
  const imageSavePath = path.join(temp, `preview-${suffix}.png`);
  const fileSavePath = path.join(temp, `saved-${suffix}.txt`);
  await copyFile(path.resolve('assets/icon.png'), imagePath);
  await writeFile(filePath, `files ui content ${suffix}\n`, 'utf8');
  const iconBytes = await readFile(imagePath);
  const textBytes = await readFile(filePath);
  await mkdir('test-results', { recursive: true });

  const app = await launchApp(appEnv(), { groupInfoSheet: true });
  t.after(async () => { await app.close().catch(() => {}); });
  const page = await app.firstWindow();
  const consoleErrors = [];
  page.on('pageerror', error => consoleErrors.push(error.message));
  page.on('console', message => { if (message.type() === 'error') consoleErrors.push(message.text()); });

  // Test-harness-only OS dialog replacement. Production keeps the real Electron
  // dialog; no file path or test flag is exposed to the renderer.
  await app.evaluate(({ dialog }) => {
    const state = { open: [], save: null };
    globalThis.__filesDialog = state;
    dialog.showOpenDialog = async () => {
      const selected = state.open.shift();
      return selected ? { canceled: false, filePaths: [selected] } : { canceled: true, filePaths: [] };
    };
    dialog.showSaveDialog = async () => {
      const selected = state.save;
      state.save = null;
      return selected ? { canceled: false, filePath: selected } : { canceled: true };
    };
  });

  await loginUi(page, userAName, password);
  const groupRow = page.locator(`[data-room-id="${group.id}"]`);
  await groupRow.waitFor({ timeout: 30000 });
  await groupRow.click();
  await page.getByRole('heading', { name: groupName, exact: true }).waitFor({ timeout: 20000 });

  // The image target rejects a non-image and keeps the focused retry controls.
  await setOpenPath(app, filePath);
  await page.getByRole('button', { name: '添加附件', exact: true }).click();
  await page.getByRole('button', { name: '图片', exact: true }).click();
  await page.getByText('所选文件不是可用图片。', { exact: true }).waitFor({ timeout: 30000 });
  assert.equal(await page.getByRole('button', { name: '发送图片消息', exact: true }).count(), 0);
  await page.getByRole('button', { name: '移除', exact: true }).click();
  await page.getByText('所选文件不是可用图片。', { exact: true }).waitFor({ state: 'detached' });

  // Image upload and send.
  await setOpenPath(app, imagePath);
  await page.getByRole('button', { name: '添加附件', exact: true }).click();
  await page.getByRole('button', { name: '图片', exact: true }).click();
  await page.getByRole('button', { name: '发送图片消息', exact: true }).click({ timeout: 30000 });
  const imagePreviewButton = page.getByRole('button', { name: `预览图片：${imageName}`, exact: true });
  await imagePreviewButton.waitFor({ timeout: 30000 });
  const imageRow = page.locator('[data-message-id]').filter({ has: imagePreviewButton });
  await imageRow.waitFor();
  const imageMessageId = await imageRow.getAttribute('data-message-id');
  assert.match(imageMessageId ?? '', /^[1-9][0-9]{0,18}$/);

  await imagePreviewButton.click();
  let dialog = dialogWithHeading(page, '图片预览');
  await dialog.waitFor();
  await settledContrast(page, 'files-image-preview');
  await setSavePath(app, imageSavePath);
  await dialog.getByRole('button', { name: '保存', exact: true }).click();
  await dialog.getByText('已保存。', { exact: true }).waitFor({ timeout: 30000 });
  assert.deepEqual(await readFile(imageSavePath), iconBytes);

  // Recall while the preview is open: Dialog closes and the row becomes a tombstone.
  await api('collaboration', `/v1/rooms/${group.id}/messages/${imageMessageId}/recall`, {
    method: 'POST', headers: bearer(loginA.access_token),
  });
  await dialog.waitFor({ state: 'detached', timeout: 20000 });
  const imageMessageRow = page.locator(`[data-message-id="${imageMessageId}"]`);
  await imageMessageRow.getByText('消息已撤回', { exact: true }).waitFor({ timeout: 20000 });
  assert.equal(await imagePreviewButton.count(), 0);

  // File target: card shows the Files metadata and saves through the Main dialog.
  await setOpenPath(app, filePath);
  await page.getByRole('button', { name: '添加附件', exact: true }).click();
  await page.getByRole('button', { name: '文件', exact: true }).click();
  await page.getByRole('button', { name: '发送文件消息', exact: true }).click({ timeout: 30000 });
  const fileRow = page.locator('[data-message-id]').filter({ hasText: fileName });
  await fileRow.waitFor({ timeout: 30000 });
  const fileMessageId = await fileRow.getAttribute('data-message-id');
  assert.match(fileMessageId ?? '', /^[1-9][0-9]{0,18}$/);
  await fileRow.getByText(fileName, { exact: true }).waitFor();
  await setSavePath(app, fileSavePath);
  await fileRow.getByRole('button', { name: '保存', exact: true }).click();
  await fileRow.getByText('已保存。', { exact: true }).waitFor({ timeout: 30000 });
  assert.deepEqual(await readFile(fileSavePath), textBytes);
  await api('collaboration', `/v1/rooms/${group.id}/messages/${fileMessageId}/recall`, {
    method: 'POST', headers: bearer(loginA.access_token),
  });
  const fileMessageRow = page.locator(`[data-message-id="${fileMessageId}"]`);
  await fileMessageRow.getByText('消息已撤回', { exact: true }).waitFor({ timeout: 20000 });
  await fileMessageRow.getByRole('button', { name: '保存', exact: true }).waitFor({ state: 'detached' });

  // Sticker is previewable but has no save/favorite entry.
  await setOpenPath(app, imagePath);
  await page.getByRole('button', { name: '添加附件', exact: true }).click();
  await page.getByRole('button', { name: '上传图片作为表情发送', exact: true }).click();
  await page.getByRole('button', { name: '发送表情', exact: true }).click({ timeout: 30000 });
  const stickerPreviewButton = page.getByRole('button', { name: `预览表情：${imageName}`, exact: true });
  await stickerPreviewButton.waitFor({ timeout: 30000 });
  await stickerPreviewButton.click();
  dialog = dialogWithHeading(page, '表情预览');
  await dialog.waitFor();
  assert.equal(await dialog.getByRole('button', { name: '保存', exact: true }).count(), 0);
  await page.keyboard.press('Escape');
  await dialog.waitFor({ state: 'detached', timeout: 10000 });
  await page.waitForFunction(
    name => document.activeElement?.getAttribute('aria-label') === name,
    `预览表情：${imageName}`,
  );
  await settledContrast(page, 'files-room');

  // Group info: bump the profile via the real API while the sheet still holds
  // the old version, then upload. The stale PATCH must surface the 409 and
  // refresh; the manual retry then uses the new version.
  await page.getByRole('button', { name: '群信息', exact: true }).click();
  let sheet = dialogWithHeading(page, '群信息');
  await sheet.waitFor();
  await sheet.getByRole('heading', { name: '群头像', exact: true }).waitFor();
  const detail = await api('collaboration', `/v1/rooms/${group.id}`, {
    headers: { authorization: `Bearer ${loginA.access_token}` },
  });
  const renamed = `${groupName} v2`;
  await api('collaboration', `/v1/rooms/${group.id}`, {
    method: 'PATCH',
    headers: bearer(loginA.access_token),
    body: JSON.stringify({ expected_profile_version: detail.profile_version, name: renamed }),
  });
  await setOpenPath(app, imagePath);
  await sheet.getByRole('button', { name: '设置头像', exact: true }).click();
  await sheet.getByText('群资料已更新，请刷新后重试。', { exact: true }).waitFor({ timeout: 30000 });
  await sheet.getByText(renamed, { exact: true }).waitFor({ timeout: 20000 });

  await setOpenPath(app, imagePath);
  await sheet.getByRole('button', { name: '设置头像', exact: true }).click();
  await sheet.getByText('群头像已更新。', { exact: true }).waitFor({ timeout: 30000 });
  const groupAvatarImage = page.locator(`img[alt="${renamed}的群头像"]`);
  await groupAvatarImage.first().waitFor({ timeout: 20000 });
  await settledContrast(page, 'files-group-avatar-sheet');
  await page.screenshot({ path: 'test-results/files-group-avatar.png' });

  await sheet.getByRole('button', { name: '更换头像', exact: true }).waitFor();
  await sheet.getByRole('button', { name: '移除头像', exact: true }).click();
  const removeDialog = dialogWithHeading(page, '移除群头像');
  await removeDialog.waitFor();
  await removeDialog.getByRole('button', { name: '移除头像', exact: true }).click();
  await sheet.getByText('群头像已移除。', { exact: true }).waitFor({ timeout: 20000 });
  await groupAvatarImage.first().waitFor({ state: 'detached', timeout: 20000 });

  await setOpenPath(app, imagePath);
  await sheet.getByRole('button', { name: '设置头像', exact: true }).click();
  await sheet.getByText('群头像已更新。', { exact: true }).waitFor({ timeout: 30000 });
  await groupAvatarImage.first().waitFor({ timeout: 20000 });
  await sheet.getByRole('button', { name: '关闭', exact: true }).click();
  await sheet.waitFor({ state: 'detached' });

  await page.screenshot({ path: 'test-results/files-room.png' });
  await app.evaluate(({ BrowserWindow }) => {
    BrowserWindow.getAllWindows()[0].setMinimumSize(390, 640);
    BrowserWindow.getAllWindows()[0].setSize(390, 844);
  });
  await page.waitForFunction(() => window.innerWidth === 390);
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth), true);
  await app.evaluate(({ BrowserWindow }) => {
    BrowserWindow.getAllWindows()[0].setSize(1200, 800);
  });
  // The final member check exercises the Sheet. The layout suite covers
  // member permissions in the 1280px sidebar.
  await page.waitForFunction(() => window.innerWidth === 1200);

  await page.getByRole('button', { name: '设置', exact: true }).click();
  const settings = page.getByRole('dialog');
  await settings.waitFor();
  await settings.getByRole('button', { name: '退出登录', exact: true }).click();
  await page.getByRole('heading', { name: '登录' }).waitFor();
  await loginUi(page, userBName, password);
  await page.locator(`[data-room-id="${group.id}"]`).waitFor({ timeout: 30000 });
  await page.locator(`[data-room-id="${group.id}"]`).click();
  await page.getByRole('heading', { name: renamed, exact: true }).waitFor({ timeout: 20000 });
  await page.getByRole('button', { name: '群信息', exact: true }).click();
  sheet = dialogWithHeading(page, '群信息');
  await sheet.waitFor();
  await sheet.getByRole('heading', { name: '群头像', exact: true }).waitFor();
  await sheet.getByText('仅群主和管理员可以修改群头像。', { exact: true }).waitFor();
  assert.equal(await sheet.getByRole('button', { name: /头像$/ }).count(), 0);
  await page.locator(`img[alt="${renamed}的群头像"]`).first().waitFor({ timeout: 20000 });
  await settledContrast(page, 'files-member-sheet');
  await page.screenshot({ path: 'test-results/files-member.png' });

  assert.ok(a.user.id);
  assert.deepEqual(consoleErrors, []);
});
