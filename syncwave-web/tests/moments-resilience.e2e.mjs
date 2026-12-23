import test from 'node:test';
import assert from 'node:assert/strict';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { mkdir } from 'node:fs/promises';
import {
  appEnv,
  dialogWithHeading,
  launchApp,
  loginUi,
  registerApi,
  uniqueSuffix,
} from './chat-helpers.mjs';

async function setOpenPath(app, filePath) {
  await app.evaluate((_electron, value) => {
    globalThis.__filesDialog.open.length = 0;
    globalThis.__filesDialog.open.push(value);
  }, filePath);
}

function docker(action, container) {
  execFileSync('wsl', ['-d', 'Ubuntu-22.04', '--exec', 'docker', action, container], {
    stdio: 'ignore',
  });
}

async function waitForFilesReady() {
  for (let attempt = 0; attempt < 40; attempt += 1) {
    try {
      const response = await fetch('http://127.0.0.1:17005/health/ready');
      if (response.ok) return;
    } catch { /* startup window */ }
    await new Promise(resolve => setTimeout(resolve, 500));
  }
  throw new Error('files service did not become ready');
}

test('Moments upload failure is shown and retry succeeds after Files recovers', { timeout: 240000 }, async t => {
  const suffix = uniqueSuffix();
  const username = `momentsretry_${suffix}`;
  const password = 'moments retry password 123';
  await registerApi(username, password, 'Moments Retry');
  const imagePath = path.resolve('assets/icon.png');
  const evidence = path.resolve('../docs/engineering/evidence/social-moments/20261218-apply/e2e-resilience');
  await mkdir(evidence, { recursive: true });
  const app = await launchApp(appEnv());
  let filesStopped = false;
  t.after(async () => {
    try {
      if (filesStopped) docker('start', 'social-it-files');
      await app.close().catch(() => {});
    } catch { /* final service state is checked by evidence scripts */ }
  });
  const page = await app.firstWindow();
  await app.evaluate(({ dialog }) => {
    const state = { open: [], save: null };
    globalThis.__filesDialog = state;
    dialog.showOpenDialog = async () => {
      const selected = state.open.shift();
      return selected ? { canceled: false, filePaths: [selected] } : { canceled: true, filePaths: [] };
    };
    dialog.showSaveDialog = async () => ({ canceled: true, filePath: '' });
  });
  await loginUi(page, username, password);
  await page.getByRole('button', { name: '朋友圈', exact: true }).click();
  await page.getByRole('heading', { name: '朋友圈', exact: true }).waitFor({ timeout: 20000 });
  await page.getByText('还没有朋友圈', { exact: true }).waitFor({ timeout: 20000 });

  docker('stop', 'social-it-files');
  filesStopped = true;
  try {
    const content = `moments retry image ${suffix}`;
    await setOpenPath(app, imagePath);
    await page.getByRole('button', { name: '发布朋友圈', exact: true }).click();
    const dialog = dialogWithHeading(page, '发布朋友圈');
    await dialog.getByLabel('文字').fill(content);
    await dialog.getByRole('button', { name: '添加图片', exact: true }).click();
    await dialog.getByText('上传失败', { exact: true }).waitFor({ timeout: 60000 });
    const retry = dialog.getByRole('button', { name: /^重试上传/ });
    await retry.waitFor({ timeout: 10000 });
    await page.screenshot({ path: path.join(evidence, `upload-failed-${suffix}.png`), animations: 'disabled' });
    docker('start', 'social-it-files');
    filesStopped = false;
    await waitForFilesReady();
    await retry.click();
    await dialog.getByText('已上传', { exact: true }).waitFor({ timeout: 60000 });
    await dialog.getByRole('button', { name: '发布', exact: true }).click();
    await dialog.waitFor({ state: 'detached', timeout: 30000 });
    const card = page.locator('[data-moment-id]').filter({ hasText: content });
    await card.waitFor({ timeout: 30000 });
    await card.getByRole('button', { name: '查看朋友圈图片', exact: true }).click();
    const viewer = dialogWithHeading(page, '查看媒体');
    await viewer.getByRole('img', { name: '朋友圈图片' }).waitFor({ timeout: 30000 });
    await page.keyboard.press('Escape');
    await viewer.waitFor({ state: 'detached', timeout: 10000 });
  } finally {
    if (filesStopped) docker('start', 'social-it-files');
  }
});

test('Moments upload can be cancelled while Files is slow without creating a moment', { timeout: 240000 }, async t => {
  const suffix = uniqueSuffix();
  const username = `momentscancel_${suffix}`;
  const password = 'moments cancel password 123';
  await registerApi(username, password, 'Moments Cancel');
  const imagePath = path.resolve('assets/icon.png');
  const evidence = path.resolve('../docs/engineering/evidence/social-moments/20261218-apply/e2e-resilience');
  await mkdir(evidence, { recursive: true });
  const app = await launchApp(appEnv());
  let filesPaused = false;
  t.after(async () => {
    try {
      if (filesPaused) docker('unpause', 'social-it-files');
      await app.close().catch(() => {});
    } catch { /* final service state is checked by evidence scripts */ }
  });
  const page = await app.firstWindow();
  await app.evaluate(({ dialog }) => {
    const state = { open: [], save: null };
    globalThis.__filesDialog = state;
    dialog.showOpenDialog = async () => {
      const selected = state.open.shift();
      return selected ? { canceled: false, filePaths: [selected] } : { canceled: true, filePaths: [] };
    };
    dialog.showSaveDialog = async () => ({ canceled: true, filePath: '' });
  });
  await loginUi(page, username, password);
  await page.getByRole('button', { name: '朋友圈', exact: true }).click();
  await page.getByRole('heading', { name: '朋友圈', exact: true }).waitFor({ timeout: 20000 });
  await page.getByText('还没有朋友圈', { exact: true }).waitFor({ timeout: 20000 });
  docker('pause', 'social-it-files');
  filesPaused = true;
  try {
    await setOpenPath(app, imagePath);
    await page.getByRole('button', { name: '发布朋友圈', exact: true }).click();
    const dialog = dialogWithHeading(page, '发布朋友圈');
    await dialog.getByRole('button', { name: '添加图片', exact: true }).click();
    const cancel = dialog.getByRole('button', { name: /^取消上传/ });
    await cancel.waitFor({ timeout: 20000 });
    await page.screenshot({ path: path.join(evidence, `upload-active-${suffix}.png`), animations: 'disabled' });
    await cancel.click();
    await cancel.waitFor({ state: 'detached', timeout: 20000 });
    assert.equal(await dialog.getByText('已上传', { exact: true }).count(), 0);
    await dialog.getByRole('button', { name: '取消', exact: true }).click();
    await dialog.waitFor({ state: 'detached', timeout: 10000 });
    docker('unpause', 'social-it-files');
    filesPaused = false;
    await waitForFilesReady();
    await page.getByText('还没有朋友圈', { exact: true }).waitFor({ timeout: 20000 });
  } finally {
    if (filesPaused) docker('unpause', 'social-it-files');
  }
});
