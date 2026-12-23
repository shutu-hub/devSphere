import assert from 'node:assert/strict';
import { mkdtempSync } from 'node:fs';
import http from 'node:http';
import { tmpdir } from 'node:os';
import path from 'node:path';
import test from 'node:test';
import { appEnv, bearer, createDirect, launchApp, listMessages, loginApi, loginUi, makeFriends, registerApi, services, uniqueSuffix } from './chat-helpers.mjs';
import { createFixtureGroup, isCandidateRoom } from './chat-candidate-fixture.mjs';

async function prepareStickerActors(suffix, password) {
  for (let attempt = 0; attempt < 40; attempt += 1) {
    const attemptSuffix = attempt ? `${suffix}_${attempt}` : suffix;
    const first = `packs_a_${attemptSuffix}`;
    const second = `packs_b_${attemptSuffix}`;
    await registerApi(first, password);
    const other = await registerApi(second, password);
    const a = await loginApi(first, password);
    const b = await loginApi(second, password);
    await makeFriends(a.access_token, b.access_token, other.user.id);
    const direct = await createDirect(a.access_token, other.user.id);
    if (isCandidateRoom(direct)) return { first, second, a, b, other, direct };
  }
  assert.fail('sticker fixture needs a real direct room owned by the isolated candidate');
}

test('two published packs work with real direct and group messages in packaged Electron', { timeout: 130000 }, async t => {
  const suffix = uniqueSuffix();
  const password = 'Pack E2E password 2026+';
  const { first, second, a, b, other, direct } = await prepareStickerActors(suffix, password);
  const group = await createFixtureGroup(a.access_token, `官方表情 ${suffix}`, [other.user.id]);

  const packEndpoint = `${services.files}/v1/sticker-packs`;
  const unauthorized = await fetch(packEndpoint);
  assert.equal(unauthorized.status, 401);
  const firstPage = await fetch(`${packEndpoint}?limit=1`, { headers: bearer(a.access_token) });
  assert.equal(firstPage.status, 200);
  const page = await firstPage.json();
  assert.equal(page.packs.length, 1);
  assert.equal(page.next_after, page.packs[0].id);
  const secondPage = await fetch(`${packEndpoint}?limit=1&after=${page.next_after}`, { headers: bearer(a.access_token) });
  assert.equal(secondPage.status, 200);
  const remaining = await secondPage.json();
  assert.equal(remaining.packs.length, 1);
  assert.equal(remaining.next_after, null);
  const packs = [...page.packs, ...remaining.packs];
  assert.deepEqual(new Set(packs.map(pack => pack.title)), new Set(['日常', '立体']));
  assert.ok(packs.every(pack => pack.items.length === 12));
  assert.equal(new Set(packs.flatMap(pack => pack.items.map(item => item.file_id))).size, 24);

  let fixtureOffline = true;
  const upstream = new URL(services.files);
  const proxy = http.createServer((request, response) => {
    if (fixtureOffline && new URL(request.url, upstream).pathname === '/v1/sticker-packs') {
      request.socket.destroy();
      return;
    }
    const forward = http.request(new URL(request.url, upstream), {
      method: request.method, headers: { ...request.headers, host: upstream.host },
    }, returned => {
      response.writeHead(returned.statusCode, returned.headers);
      returned.pipe(response);
    });
    forward.on('error', () => response.destroy());
    response.on('close', () => forward.destroy());
    request.pipe(forward);
  });
  await new Promise((resolve, reject) => proxy.once('error', reject).listen(0, '127.0.0.1', resolve));
  t.after(() => {
    proxy.closeAllConnections();
    return new Promise(resolve => proxy.close(resolve));
  });
  const sender = await launchApp(appEnv({ SYNCWAVE_FILES_ENDPOINT: `http://127.0.0.1:${proxy.address().port}` }));
  t.after(() => sender.close());
  const receiverEnv = appEnv({ SYNCWAVE_REALTIME_ENDPOINT: services.realtimeB });
  const receiverProfile = mkdtempSync(path.join(tmpdir(), 'syncwave-sticker-history-'));
  let receiver = await launchApp(receiverEnv, { userDataDir: receiverProfile });
  t.after(() => receiver?.close());
  const senderPage = await sender.firstWindow();
  const receiverPage = await receiver.firstWindow();
  await loginUi(senderPage, first, password);
  await loginUi(receiverPage, second, password);

  async function openPack(room, title) {
    await senderPage.locator(`[data-room-id="${room.id}"]`).click();
    await receiverPage.locator(`[data-room-id="${room.id}"]`).click();
    await senderPage.getByRole('button', { name: '表情', exact: true }).click();
    await senderPage.getByRole('tab', { selected: true }).press('End');
    const panel = senderPage.getByRole('tabpanel', { name: '套装' });
    if (fixtureOffline) {
      await panel.getByText('无法加载表情套装', { exact: true }).waitFor();
      fixtureOffline = false;
      await panel.getByRole('button', { name: '重试', exact: true }).click();
    }
    await panel.getByRole('button', { name: title, exact: true }).click();
    await panel.getByRole('searchbox', { name: '搜索套装表情' }).fill('庆祝');
    return panel;
  }

  const receivedStickers = [];
  for (const [room, title] of [[direct, '日常'], [group, '立体']]) {
    const panel = await openPack(room, title);
    const send = panel.getByRole('button', { name: '发送套装表情：庆祝', exact: true });
    const file = packs.find(pack => pack.title === title).items.find(item => item.title === '庆祝');
    if (title === '立体') {
      await panel.getByRole('button', { name: '收藏：庆祝', exact: true }).click();
      await panel.getByRole('button', { name: '已收藏：庆祝', exact: true }).waitFor();
    }
    await send.click();
    const received = receiverPage.locator('[data-message-id]').filter({ has: receiverPage.locator('img[src^="blob:"]') });
    try {
      await received.waitFor({ timeout: 20000 });
    } catch (error) {
      const history = await listMessages(b.access_token, room.id);
      const log = receiverPage.getByRole('log', { name: '消息列表' });
      const rows = await log.locator('[data-message-id]').count();
      const alerts = await log.getByRole('alert').allTextContents();
      const persisted = history.items.filter(item => item.content_type === 'sticker' &&
        JSON.parse(item.content).file_id === file.file_id).length;
      throw new Error(`${title} receiver timed out. History=${persisted}, renderer rows=${rows}, alerts=${JSON.stringify(alerts)}`, { cause: error });
    }
    const id = await received.getAttribute('data-message-id');
    receivedStickers.push({ roomId: room.id, messageId: id });
    await receiverPage.reload();
    await receiverPage.locator(`[data-room-id="${room.id}"]`).click();
    await receiverPage.locator(`[data-message-id="${id}"] img[src^="blob:"]`).waitFor({ timeout: 20000 });
    const history = await listMessages(b.access_token, room.id);
    assert.equal(history.items.filter(item => item.id === id && item.content_type === 'sticker' &&
      JSON.parse(item.content).file_id === file.file_id).length, 1);
  }

  await senderPage.getByRole('button', { name: '表情', exact: true }).click();
  await senderPage.getByRole('tab', { name: '最近使用', exact: true }).click();
  const recent = senderPage.getByRole('button', { name: '发送最近使用的表情：庆祝' });
  await recent.nth(1).waitFor();
  assert.equal(await recent.count(), 2);

  await sender.evaluate(({ BrowserWindow }) => {
    const window = BrowserWindow.getAllWindows()[0];
    window.setMinimumSize(390, 640);
    window.setContentSize(390, 700);
  });
  await senderPage.waitForFunction(() => innerWidth === 390);
  await senderPage.getByRole('tab', { selected: true }).press('End');
  const narrow = senderPage.getByRole('tabpanel', { name: '套装' });
  await narrow.getByRole('searchbox', { name: '搜索套装表情' }).waitFor();
  const bounds = await senderPage.getByLabel('表情面板', { exact: true }).boundingBox();
  assert.ok(bounds.x >= 0 && bounds.x + bounds.width <= 390);

  const thumbnails = narrow.locator('img[src^="blob:"]');
  await thumbnails.nth(11).waitFor();
  assert.equal(await thumbnails.count(), 12);
  const previous = await thumbnails.first().getAttribute('src');
  await narrow.getByRole('button', { name: '立体', exact: true }).click();
  const nextFile = packs.find(pack => pack.title === '立体').items[0].file_id;
  await narrow.locator(`[data-sticker-file-id="${nextFile}"] img[src^="blob:"]`).waitFor();
  await thumbnails.nth(11).waitFor();
  const stillDecodable = await senderPage.evaluate(url => new Promise(resolve => {
    const image = new Image();
    image.onload = () => resolve(true);
    image.onerror = () => resolve(false);
    image.src = url;
  }), previous);
  assert.equal(stillDecodable, false, 'switching packs revokes prior thumbnail Blob URLs');

  await receiver.close();
  receiver = undefined;
  receiver = await launchApp(receiverEnv, { userDataDir: receiverProfile });
  const reopened = await receiver.firstWindow();
  await loginUi(reopened, second, password);
  for (const { roomId, messageId } of receivedStickers) {
    await reopened.locator(`[data-room-id="${roomId}"]`).click({ timeout: 20000 });
    const sticker = reopened.locator(`[data-message-id="${messageId}"] img[src^="blob:"]`);
    await sticker.waitFor({ timeout: 20000 });
    assert.equal(await sticker.count(), 1);
  }
});
