import test from 'node:test';
import assert from 'node:assert/strict';
import http from 'node:http';
import path from 'node:path';
import { copyFile, mkdtemp } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import {
  appEnv, launchApp, loginApi, loginUi, makeFriends, registerApi,
  services, uniqueSuffix,
} from './chat-helpers.mjs';
import { contrast } from './contrast.mjs';
import { createFixtureGroup, fixtureScreenshotPath } from './chat-candidate-fixture.mjs';

async function settledContrast(page, label) {
  await page.waitForTimeout(350);
  await contrast(page, label);
}

test('real Electron Files faults: cancel upload, 503 failure/retry with real Files, text stays usable', { timeout: 240000 }, async t => {
  const actions = [];
  const filesEndpoint = new URL(services.files);
  assert.equal(filesEndpoint.protocol, 'http:');
  const realFiles = { hostname: filesEndpoint.hostname, port: filesEndpoint.port || 80 };
  const proxy = http.createServer((request, response) => {
    const action = request.method === 'POST' && request.url === '/v1/files' ? actions.shift() : null;
    if (action === 'fail' || action === 'hold') {
      request.resume();
      request.on('end', () => {
        if (action === 'fail') {
          const body = JSON.stringify({
            error: { code: 'dependency_unavailable', message: 'controlled upload failure', request_id: 'test' },
          });
          try {
            response.writeHead(503, { 'content-type': 'application/json', 'content-length': Buffer.byteLength(body) });
            response.end(body);
          } catch { /* cancelled upload */ }
          return;
        }
        setTimeout(() => {
          if (response.destroyed || response.headersSent) return;
          const body = JSON.stringify({
            error: { code: 'dependency_unavailable', message: 'controlled held upload', request_id: 'test' },
          });
          try {
            response.writeHead(503, { 'content-type': 'application/json', 'content-length': Buffer.byteLength(body) });
            response.end(body);
          } catch { /* cancelled upload */ }
        }, 3000);
      });
      return;
    }
    const upstream = http.request({
      ...realFiles, method: request.method, path: request.url, headers: request.headers,
    }, upstreamResponse => {
      response.writeHead(upstreamResponse.statusCode ?? 502, upstreamResponse.headers);
      upstreamResponse.pipe(response);
    });
    upstream.on('error', () => {
      if (!response.headersSent) response.writeHead(502);
      response.end();
    });
    request.pipe(upstream);
  });
  await new Promise(resolve => proxy.listen(0, '127.0.0.1', resolve));
  const proxyUrl = `http://127.0.0.1:${proxy.address().port}`;
  t.after(async () => {
    proxy.closeAllConnections?.();
    await new Promise(resolve => proxy.close(resolve));
  });

  const suffix = uniqueSuffix();
  const password = 'files faults password 123';
  const usernameA = `uiffa_${suffix}`;
  const usernameB = `uiffb_${suffix}`;
  const b = await registerApi(usernameB, password, 'Fault Bob');
  const loginB = await loginApi(usernameB, password);
  await registerApi(usernameA, password, 'Fault Alice');
  const loginA = await loginApi(usernameA, password);
  await makeFriends(loginA.access_token, loginB.access_token, b.user.id);
  const group = await createFixtureGroup(loginA.access_token, `Fault Files ${suffix}`, [b.user.id]);
  const temp = await mkdtemp(path.join(tmpdir(), 'syncwave-files-fault-'));
  const imageName = `fault-${suffix}.png`;
  const imagePath = path.join(temp, imageName);
  await copyFile(path.resolve('assets/icon.png'), imagePath);

  const app = await launchApp(appEnv({ SYNCWAVE_FILES_ENDPOINT: proxyUrl }));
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
    dialog.showSaveDialog = async () => {
      state.save = state.save ?? null;
      return { canceled: true };
    };
  });
  await loginUi(page, usernameA, password);
  await page.locator(`[data-room-id="${group.id}"]`).waitFor({ timeout: 30000 });
  await page.locator(`[data-room-id="${group.id}"]`).click();
  await page.getByRole('heading', { name: group.name, exact: true }).waitFor({ timeout: 20000 });

  async function chooseImage() {
    await app.evaluate((_electron, filePath) => {
      globalThis.__filesDialog.open.length = 0;
      globalThis.__filesDialog.open.push(filePath);
    }, imagePath);
    await page.getByRole('button', { name: '添加附件', exact: true }).click();
    await page.getByRole('button', { name: '图片', exact: true }).click();
  }

  // Hold the first upload in flight: cancel must clear the attachment and Main task.
  actions.push('hold');
  await chooseImage();
  await page.getByRole('button', { name: '取消上传', exact: true }).waitFor({ timeout: 20000 });
  await page.getByRole('button', { name: '取消上传', exact: true }).click();
  await page.getByRole('button', { name: '取消上传', exact: true }).waitFor({ state: 'detached', timeout: 10000 });
  assert.equal(await page.getByRole('button', { name: '发送图片消息', exact: true }).count(), 0);

  // Next upload receives a real 503 through the test-only Files fault proxy,
  // then the explicit retry is forwarded to the real Files service.
  actions.push('fail', 'pass');
  await chooseImage();
  const failureAlert = page.getByRole('alert').filter({ hasText: '文件服务暂时不可用。' });
  await failureAlert.waitFor({ timeout: 30000 });
  await failureAlert.getByRole('button', { name: '重试', exact: true }).waitFor();
  await settledContrast(page, 'files-upload-failure');

  // A Files failure must not prevent ordinary text chat.
  await page.getByLabel('输入消息').fill('text still works while files are failing');
  await page.getByRole('button', { name: '发送', exact: true }).click();
  await page.getByRole('log', { name: '消息列表' })
    .getByText('text still works while files are failing', { exact: true }).waitFor({ timeout: 20000 });

  await failureAlert.getByRole('button', { name: '重试', exact: true }).click();
  await page.getByRole('button', { name: '发送图片消息', exact: true }).waitFor({ timeout: 30000 });
  await page.getByRole('button', { name: '发送图片消息', exact: true }).click();
  await page.getByRole('button', { name: `预览图片：${imageName}`, exact: true }).waitFor({ timeout: 30000 });
  await page.screenshot({ path: fixtureScreenshotPath('files-faults.png') });
  assert.deepEqual(consoleErrors, []);
});
