import test from 'node:test';
import assert from 'node:assert/strict';
import { randomBytes } from 'node:crypto';
import {
  api, appEnv, bearer, launchApp, loginApi, loginUi, makeFriends, registerApi, services, uniqueSuffix,
} from './chat-helpers.mjs';
import { startCollaborationProxy } from './chat-collaboration-proxy.mjs';
import { createFixtureGroup, fixtureScreenshotPath } from './chat-candidate-fixture.mjs';

async function checkLongHistory(t, readingOffset, seedCount = 250) {
  const suffix = uniqueSuffix();
  const userA = `hista_${suffix}`;
  const userB = `histb_${suffix}`;
  const password = 'history chat password 123';
  const group = `History ${suffix}`;
  await registerApi(userA, password);
  const b = await registerApi(userB, password);
  const login = await loginApi(userA, password);
  const loginB = await loginApi(userB, password);
  await makeFriends(login.access_token, loginB.access_token, b.user.id);
  const room = await createFixtureGroup(login.access_token, group, [b.user.id]);
  for (let i = 1; i <= seedCount; i += 1) {
    // Historical seed needs no notifications. Interactive sends use the normal UI.
    await api('collaboration', `/v1/rooms/${room.id}/messages`, {
      method: 'POST', headers: bearer(login.access_token),
      body: JSON.stringify({ client_msg_id: randomBytes(16).toString('hex'), content_type: 'text/plain',
        content: `seed-${String(i).padStart(4, '0')}`, metadata: { not_offline_push: true },
      }),
    });
  }

  const proxy = await startCollaborationProxy({ upstream: services.collaboration });
  t.after(() => proxy.close());
  const app = await launchApp(appEnv({ SYNCWAVE_COLLABORATION_ENDPOINT: proxy.url }));
  t.after(async () => { await app.close().catch(() => {}); });
  const page = await app.firstWindow();
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  page.on('console', message => { if (message.type() === 'error') errors.push(message.text()); });
  await loginUi(page, userA, password);
  await page.locator(`[data-room-id="${room.id}"]`).click();
  const log = page.getByRole('log', { name: '消息列表' });
  await log.getByText(`seed-${String(seedCount).padStart(4, '0')}`, { exact: true }).waitFor({ timeout: 30000 });
  await page.waitForFunction(() => {
    const viewport = document.querySelector('[role="log"][aria-label="消息列表"]');
    return viewport && viewport.scrollHeight - viewport.scrollTop - viewport.clientHeight < 4;
  });
  await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));

  const older = proxy.holdNextOlder(room.id);
  t.after(older.release);
  const beforeHeight = await page.evaluate(() => {
    const element = document.querySelector('[role="log"][aria-label="消息列表"]');
    if (!element) throw new Error('no message log');
    element.scrollTop = 0;
    return element.scrollHeight;
  });
  const precedingPage = await older.observed;
  assert.equal(precedingPage.status, 200);
  assert.ok(JSON.parse(precedingPage.body).items.length > 0);
  const loading = page.getByText('正在加载更早消息…', { exact: true });
  await loading.waitFor({ timeout: 2200 });
  await log.evaluate((element, offset) => { element.scrollTop = offset; }, readingOffset);
  await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
  const before = await page.waitForFunction(() => {
    const viewport = document.querySelector('[role="log"][aria-label="消息列表"]');
    if (!viewport || viewport.scrollTop > 200) return null;
    const bounds = viewport.getBoundingClientRect();
    for (const row of viewport.querySelectorAll('[data-message-id]')) {
      const rect = row.getBoundingClientRect();
      if (rect.bottom > bounds.top && rect.top < bounds.bottom) {
        return { id: row.dataset.messageId, top: rect.top - bounds.top };
      }
    }
    return null;
  }, null, { timeout: 4000 });
  const readAnchor = await before.jsonValue();
  older.release();
  await loading.waitFor({ state: 'detached' });
  await page.waitForFunction(previous => {
    const element = document.querySelector('[role="log"][aria-label="消息列表"]');
    return element ? element.scrollHeight > previous + 100 : false;
  }, beforeHeight, { timeout: 30000 });
  async function assertAnchor() {
    await page.waitForFunction(previous => {
      const viewport = document.querySelector('[role="log"][aria-label="消息列表"]');
      const row = viewport?.querySelector(`[data-message-id="${previous.id}"]`);
      return row && Math.abs(row.getBoundingClientRect().top - viewport.getBoundingClientRect().top - previous.top) <= 3;
    }, readAnchor, { timeout: 6000 }).catch(async error => {
      const position = await page.evaluate(id => {
        const viewport = document.querySelector('[role="log"][aria-label="消息列表"]');
        const row = viewport?.querySelector(`[data-message-id="${id}"]`);
        return { top: row ? row.getBoundingClientRect().top - viewport.getBoundingClientRect().top : null,
          scrollTop: viewport?.scrollTop, scrollHeight: viewport?.scrollHeight };
      }, readAnchor.id);
      throw new Error(`History anchor moved from ${readAnchor.top}px: ${JSON.stringify(position)}`, { cause: error });
    });
  }

  await assertAnchor();
  assert.ok(await log.locator('[data-message-id]').count() < 100);

  const priorHeight = await log.evaluate(element => element.scrollHeight);
  const receivedWhileReading = `新消息 ${suffix}`;
  await api('collaboration', `/v1/rooms/${room.id}/messages`, {
    method: 'POST', headers: bearer(loginB.access_token),
    body: JSON.stringify({ client_msg_id: randomBytes(16).toString('hex'), content_type: 'text/plain',
      content: receivedWhileReading, metadata: { not_offline_push: true },
    }),
  });
  await page.waitForFunction(previous =>
    document.querySelector('[role="log"][aria-label="消息列表"]')?.scrollHeight > previous,
  priorHeight, { timeout: 15000 });
  await assertAnchor();
  await page.getByRole('button', { name: '跳到最新消息', exact: true }).click();
  await log.getByText(receivedWhileReading, { exact: true }).waitFor({ timeout: 20000 });
  const composer = page.getByLabel('输入消息');

  async function waitForSent(text) {
    const sent = log.locator('[data-message-id]').filter({ hasText: text });
    try {
      await sent.waitFor({ timeout: 4000 });
    } catch (error) {
      const pending = log.locator('[data-client-msg-id]').filter({ hasText: text });
      const check = pending.getByRole('button', { name: '检查发送结果', exact: true });
      if (!await check.isVisible()) {
        if (await sent.isVisible()) return sent;
        throw error;
      }
      await check.click();
      await sent.waitFor({ timeout: 15000 });
      console.log('Used authoritative send status after an online delivery gap');
    }
    return sent;
  }

  await composer.fill('multi line');
  await composer.press('Shift+Enter');
  await page.keyboard.type('second line');
  assert.match(await composer.inputValue(), /multi line\nsecond line/);
  assert.equal(await page.locator('[data-message-id]').filter({ hasText: 'multi line' }).count(), 0);
  await composer.press('Enter');
  const multiline = await waitForSent('multi line');
  assert.match(await multiline.locator('[data-slot="bubble-content"]').innerText(), /multi line\s+second line/);

  await composer.fill('中文正在组字');
  await composer.dispatchEvent('compositionstart');
  await composer.dispatchEvent('keydown', { key: 'Enter', code: 'Enter', isComposing: true });
  assert.equal(await composer.inputValue(), '中文正在组字');
  assert.equal(await page.locator('[data-message-id]').filter({ hasText: '中文正在组字' }).count(), 0);
  await composer.dispatchEvent('compositionend');
  await composer.fill('中文输入完成');
  await composer.press('Enter');
  await waitForSent('中文输入完成');
  await page.screenshot({ path: fixtureScreenshotPath('chat-history.png', `chat-history-${readingOffset}-${seedCount}.png`) });
  assert.deepEqual(errors, []);
}

test('real history keeps the reading anchor at the top of the loaded page', { timeout: 300000 },
  t => checkLongHistory(t, 0));
test('real history keeps the reading anchor after scrolling during the request', { timeout: 300000 },
  t => checkLongHistory(t, 120));
test('real history keeps the reading anchor when the earliest visible page arrives', { timeout: 300000 },
  t => checkLongHistory(t, 0, 100));
