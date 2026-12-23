import assert from 'node:assert/strict';
import { randomBytes } from 'node:crypto';
import { mkdir, readFile } from 'node:fs/promises';
import path from 'node:path';
import test from 'node:test';
import { api, appEnv, bearer, createGroup, launchApp, loginApi, loginUi, makeFriends, registerApi, services, uniqueSuffix, waitForPersisted } from './chat-helpers.mjs';
import { createFixtureGroup } from './chat-candidate-fixture.mjs';
import { startCollaborationProxy } from './chat-collaboration-proxy.mjs';
import { contrast } from './contrast.mjs';

test('Windows Agent workspace protects settings and supports keyboard access to real chat sources', { timeout: 150000 }, async t => {
  const runtimeReady = process.env.SYNCWAVE_TEST_AGENT_RUNTIME_READY === '1';
  const evidence = process.env.SYNCWAVE_TEST_AGENT_CAPTURE;
  const suffix = uniqueSuffix();
  const password = 'Agent-settings-isolated-2026';
  const first = `aglocal_a_${suffix}`;
  const second = `aglocal_b_${suffix}`;
  const alice = await registerApi(first, password);
  const bob = await registerApi(second, password);
  let groupName = `Agent source picker ${suffix}`;
  const selectedText = `Synthetic message ${suffix}`;
  let sourceProxy;
  if (runtimeReady) {
    const sender = await loginApi(first, password);
    const peer = await loginApi(second, password);
    await makeFriends(sender.access_token, peer.access_token, bob.user.id);
    const room = await createFixtureGroup(sender.access_token, groupName, [bob.user.id]);
    groupName = room.name;
    await createGroup(sender.access_token, `${groupName} 旁路`, [bob.user.id]);
    const clientId = randomBytes(16).toString('hex');
    await api('collaboration', `/v1/rooms/${room.id}/messages`, {
      method: 'POST', headers: bearer(peer.access_token),
      body: JSON.stringify({ client_msg_id: clientId, content_type: 'text/plain', content: selectedText,
        metadata: { not_offline_push: true },
      }),
    });
    await waitForPersisted(peer.access_token, room.id, clientId);
    sourceProxy = await startCollaborationProxy({ upstream: services.collaboration });
    t.after(() => sourceProxy.close());
  }
  const app = await launchApp(appEnv(sourceProxy ? { SYNCWAVE_COLLABORATION_ENDPOINT: sourceProxy.url } : {}));
  t.after(() => app.close());
  const page = await app.firstWindow();
  await loginUi(page, first, password);
  await page.getByRole('button', { name: 'Agent', exact: true }).click();
  await page.getByText(runtimeReady ? '配置模型和你的 OpenAI API Key 后开始对话。' : '未安装同频支持的 Agent 运行时。', { exact: true }).waitFor();
  const secret = `local-only-${randomBytes(24).toString('hex')}`;
  await page.getByRole('button', { name: '模型设置', exact: true }).click();
  const settings = page.getByRole('dialog', { name: '模型设置' });
  if (evidence) {
    await mkdir(evidence, { recursive: true });
    await settings.waitFor();
    await page.screenshot({ path: path.join(evidence, 'agent-model-settings.png'), animations: 'disabled' });
  }
  await settings.getByLabel('模型', { exact: true }).fill('fixture-model');
  await settings.getByLabel('API Key').fill(secret);
  await settings.getByRole('button', { name: '保存模型设置' }).click();
  await settings.waitFor({ state: 'detached' });
  await page.waitForFunction(() => document.activeElement?.getAttribute('aria-label') === '模型设置', null, { timeout: 3500 });
  const status = await page.evaluate(() => window.syncwave.agent.status());
  assert.deepEqual(status, { ok: true, data: { runtimeReady, model: 'fixture-model' } });
  if (runtimeReady) {
    // Local thread creation and listing never initiate a provider turn.
    await page.getByRole('button', { name: '新建 Agent 对话', exact: true }).click();
    await page.getByRole('textbox', { name: '输入 Agent 消息' }).waitFor();
    assert.equal((await page.evaluate(() => window.syncwave.agent.list({ cursor: null }))).data.threads.length, 1);

    for (const width of [1280, 960, 390]) {
      await app.evaluate(({ BrowserWindow }, width) => {
        const window = BrowserWindow.getAllWindows()[0];
        window.setMinimumSize(390, 640);
        window.setContentSize(width, 700);
      }, width);
      await page.waitForFunction(width => innerWidth === width, width);
      const sourceButton = page.getByRole('button', { name: '添加聊天内容' });
      await sourceButton.press('Enter');
      const dialog = page.getByRole('dialog');
      await dialog.getByRole('button', { name: `${groupName} 旁路`, exact: true }).waitFor();
      await dialog.getByRole('button', { name: groupName, exact: true }).press('Enter');
      await dialog.getByRole('button', { name: selectedText }).press('Enter', { timeout: 35000 });
      await dialog.getByText('最多选择 20 条文字。', { exact: false }).waitFor();
      await dialog.evaluate(element => Promise.allSettled(element.getAnimations().map(animation => animation.finished)));
      assert.equal(await page.evaluate(() => document.documentElement.scrollWidth), width);
      await contrast(page, `agent-source-${width}`);
      if (evidence) await page.screenshot({ path: path.join(evidence, `agent-source-${width}.png`), animations: 'disabled' });
      const sourceCheck = width === 1280 ? sourceProxy.gateNextBySequence() : null;
      await dialog.getByRole('button', { name: '添加 1 条', exact: true }).press('Enter');
      if (sourceCheck) {
        try {
          const observed = await sourceCheck.observed;
          assert.equal(observed.status, 200);
          assert.equal(JSON.parse(observed.body).messages[0].content, selectedText);
          assert.equal(await dialog.getByRole('button', { name: '正在核对…' }).isDisabled(), true);
          assert.equal(await page.getByRole('button', { name: '移除已选择的聊天来源' }).count(), 0);
        } finally {
          sourceCheck.release();
        }
      }
      await dialog.waitFor({ state: 'detached' });
      await page.waitForFunction(() => document.activeElement?.textContent?.trim() === '添加聊天内容', null, { timeout: 3500 });
      await page.getByRole('button', { name: '移除已选择的聊天来源' }).press('Enter');
    }

    const originalThread = (await page.evaluate(() => window.syncwave.agent.list({ cursor: null }))).data.threads[0];
    await page.getByRole('button', { name: '打开 Agent 会话' }).click();
    await page.getByRole('dialog', { name: 'Agent 会话' }).getByRole('button', { name: '新建对话' }).click();
    await page.getByRole('dialog', { name: 'Agent 会话' }).waitFor({ state: 'detached' });
    assert.equal((await page.evaluate(() => window.syncwave.agent.list({ cursor: null }))).data.threads.length, 2);
    await page.getByRole('button', { name: '删除', exact: true }).click();
    const confirmation = page.getByRole('dialog', { name: '删除 Agent 对话' });
    await confirmation.getByRole('button', { name: '删除', exact: true }).click();
    await confirmation.waitFor({ state: 'detached' });
    assert.deepEqual((await page.evaluate(() => window.syncwave.agent.list({ cursor: null }))).data.threads.map(thread => thread.id), [originalThread.id]);
  }
  const profile = await app.evaluate(({ app }) => app.getPath('userData'));
  const stored = await readFile(path.join(profile, 'agent', alice.user.id, 'credential.v1'));
  assert.ok(stored.length > secret.length && !stored.includes(secret));
  await page.getByRole('button', { name: '模型设置', exact: true }).click();
  assert.equal(await settings.getByLabel('API Key').inputValue(), '');
  await page.getByRole('button', { name: '关闭模型设置' }).click();

  const removed = await page.evaluate(() => window.syncwave.auth.logout());
  assert.equal(removed.ok, true);
  const unauthorized = await page.evaluate(() => window.syncwave.agent.status());
  assert.equal(unauthorized.error.code, 'agent_unauthorized');
  await page.reload();
  await loginUi(page, second, password);
  await page.getByRole('button', { name: 'Agent', exact: true }).click();
  assert.deepEqual(await page.evaluate(() => window.syncwave.agent.status()), { ok: true, data: { runtimeReady, model: null } });
  await app.evaluate(({ BrowserWindow }) => {
    const window = BrowserWindow.getAllWindows()[0];
    window.setMinimumSize(390, 640);
    window.setContentSize(390, 700);
  });
  await page.waitForFunction(() => innerWidth === 390);
  await page.getByRole('button', { name: '打开 Agent 会话' }).click();
  await page.getByRole('dialog', { name: 'Agent 会话' }).waitFor();
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth), 390);
  if (evidence) await page.screenshot({ path: path.join(evidence, 'agent-mobile-sessions.png'), animations: 'disabled' });
  await page.keyboard.press('Escape');
  await page.getByRole('dialog', { name: 'Agent 会话' }).waitFor({ state: 'detached' });
  await page.waitForFunction(() => document.activeElement?.getAttribute('aria-label') === '打开 Agent 会话', null, { timeout: 3500 });
});
