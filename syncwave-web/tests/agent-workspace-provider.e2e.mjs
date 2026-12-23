import assert from 'node:assert/strict';
import { randomBytes } from 'node:crypto';
import { mkdtemp, readFile, readdir, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import test from 'node:test';
import { appEnv, createGroup, launchApp, loginApi, loginUi, makeFriends, registerApi, sendApi, uniqueSuffix, waitForPersisted } from './chat-helpers.mjs';
import { installRuntimeDeltaObserver, runtimeQuestionOutcome, trackRuntimeQuestion, watchVisibleReply } from './agent-visible-timing.mjs';

const expectProviderFailure = process.env.SYNCWAVE_TEST_AGENT_EXPECT_AUTH_FAILURE === '1';
const scenario = expectProviderFailure
  ? 'provider failure recovers the packaged Agent composer'
  : 'real provider resumes and deletes ordinary threads and reads an authorized temporary IM source';

async function createSourceRoom(token, name, memberId) {
  const configured = process.env.SYNCWAVE_TEST_AGENT_ROOM_SHARDS;
  if (!configured) return createGroup(token, name, [memberId]);

  const range = /^(\d+):(\d+):(\d+)$/.exec(configured);
  assert.ok(range, 'expected source room shard range as start:end:total');
  const [start, end, total] = range.slice(1).map(Number);
  assert.ok(start >= 0 && start < end && end <= total && total <= 1024);
  for (let attempt = 0; attempt < 40; attempt += 1) {
    const room = await createGroup(token, `${name} ${attempt}`, [memberId]);
    let hash = 14695981039346656037n;
    for (const byte of Buffer.from(room.id)) hash = BigInt.asUintN(64, (hash ^ BigInt(byte)) * 1099511628211n);
    const shard = Number(hash % BigInt(total));
    if (shard >= start && shard < end) return room;
  }
  assert.fail('no authorized source room mapped to the isolated candidate');
}

test(scenario, { timeout: 250000 }, async t => {
  const key = process.env.SYNCWAVE_TEST_AGENT_OPENAI_KEY;
  const model = process.env.SYNCWAVE_TEST_AGENT_MODEL;
  assert.ok(key && model, 'provide an authorized test API key and available Codex model explicitly');
  const suffix = uniqueSuffix();
  const username = `agent_real_${suffix}`;
  const peerName = `agent_peer_${suffix}`;
  const password = 'Real-agent-probe-fixture-2026';
  await registerApi(username, password);
  const peer = await registerApi(peerName, password);
  const owner = await loginApi(username, password);
  const member = await loginApi(peerName, password);
  await makeFriends(owner.access_token, member.access_token, peer.user.id);
  const room = await createSourceRoom(owner.access_token, `Agent context ${suffix}`, peer.user.id);
  const marker = `SYNTHETIC-${randomBytes(8).toString('hex')}`;
  const clientId = randomBytes(16).toString('hex');
  await sendApi(member.access_token, room.id, `The synthetic fixture code is ${marker}.`, clientId);
  const persistedSource = await waitForPersisted(member.access_token, room.id, clientId);

  const profile = await mkdtemp(path.join(tmpdir(), 'syncwave-agent-live-test-'));
  const env = appEnv();
  delete env.SYNCWAVE_TEST_AGENT_OPENAI_KEY;
  delete env.OPENAI_API_KEY;
  delete env.OPENAI_API_KEY_2;
  let app = await launchApp(env, { userDataDir: profile });
  t.after(async () => {
    await app?.close().catch(() => {});
    await rm(path.join(profile, 'agent', owner.user.id, 'credential.v1'), { force: true });
  });
  let page = await app.firstWindow();
  await installRuntimeDeltaObserver(app);
  await loginUi(page, username, password);
  await page.getByRole('button', { name: 'Agent', exact: true }).click();
  const status = await page.evaluate(() => window.syncwave.agent.status());
  assert.equal(status.data?.runtimeReady, true, 'stage the pinned runtime in the tested Electron package');
  await page.getByRole('button', { name: '模型设置', exact: true }).click();
  const settings = page.getByRole('dialog', { name: '模型设置' });
  await settings.getByLabel('模型', { exact: true }).fill(model);
  try {
    await settings.getByLabel('API Key').fill(key);
  } catch {
    throw new Error('Could not enter the test credential in model settings');
  }
  await settings.getByRole('button', { name: '保存模型设置' }).click();
  await settings.waitFor({ state: 'detached' });
  await page.getByRole('button', { name: '新建 Agent 对话', exact: true }).click();
  const ordinary = `确认短语 ${suffix}`;
  const input = () => page.getByRole('textbox', { name: '输入 Agent 消息' });
  const log = () => page.getByRole('log', { name: 'Agent 消息' });
  const ordinaryQuestion = `请逐字复制下一行作为完整回复，只输出这一行，不加标题、Markdown、引号或说明。\n${ordinary}`;
  const ordinaryTiming = expectProviderFailure ? null : await watchVisibleReply(app, page, ordinaryQuestion);
  if (expectProviderFailure) await trackRuntimeQuestion(app, ordinaryQuestion);
  await input().fill(ordinaryQuestion);
  await page.getByRole('button', { name: '发送', exact: true }).click();
  if (expectProviderFailure) {
    await page.getByRole('alert').filter({ hasText: 'Agent 未完成回复，请检查模型、密钥或网络。' })
      .waitFor({ timeout: 80000 });
    const failure = await runtimeQuestionOutcome(app, ordinaryQuestion);
    assert.equal(failure?.runtimeTerminal, 'failed');
    console.log(JSON.stringify({ runtimeFailure: failure }));
    await page.getByRole('button', { name: '发送', exact: true }).waitFor({ timeout: 5000 });
    assert.equal(await log().getByText(ordinary, { exact: true }).count(), 0);
    await input().fill('这是用户在失败后主动发起的合成测试回合。');
    await page.getByRole('button', { name: '发送', exact: true }).click();
    await page.getByRole('alert').filter({ hasText: 'Agent 未完成回复，请检查模型、密钥或网络。' })
      .waitFor({ timeout: 80000 });
    await page.getByRole('button', { name: '发送', exact: true }).waitFor({ timeout: 5000 });
    await app.close();
    const audit = await readFile(path.join(profile, 'agent-audit.jsonl'), 'utf8');
    assert.equal(audit.includes(key), false, 'Agent diagnostics must omit the provider credential');
    const runs = audit.trim().split('\n').map(line => JSON.parse(line)).filter(event => event.kind === 'run');
    assert.deepEqual(runs.map(event => event.state), ['started', 'failed', 'started', 'failed']);
    return;
  }
  async function awaitResponse(expected, question) {
    const failed = log().getByRole('alert').filter({ hasText: /Agent/ });
    try {
      await expected.or(failed).first().waitFor({ timeout: 80000 });
    } catch (error) {
      const outcome = await runtimeQuestionOutcome(app, question);
      if (!outcome?.runtimeTerminal) throw error;
      throw new Error(`Agent response did not match the expected UI content (${JSON.stringify(outcome)})`);
    }
    if (await failed.isVisible()) {
      const outcome = await runtimeQuestionOutcome(app, question);
      throw new Error(`Agent response failed (${JSON.stringify(outcome ?? {})})`);
    }
  }
  await awaitResponse(log().getByText(ordinary, { exact: true }), ordinaryQuestion);
  await page.getByRole('button', { name: '发送', exact: true }).waitFor({ timeout: 80000 });
  const ordinaryVisible = await ordinaryTiming();

  await page.getByRole('button', { name: '添加聊天内容', exact: true }).click();
  const source = page.getByRole('dialog');
  await source.getByRole('button', { name: room.name, exact: true }).click();
  await source.getByRole('button', { name: `The synthetic fixture code is ${marker}.` }).click();
  await source.getByRole('button', { name: '添加 1 条', exact: true }).click();
  await source.waitFor({ state: 'detached' });
  const sourceQuestion = '请调用 read_selected_messages。回复第一行逐字复制你上轮的完整回复，保留原来的空格，不加冒号、标题、引号或说明。第二行只输出所选聊天内容里的合成测试代码，保持原样。';
  const sourceTiming = await watchVisibleReply(app, page, sourceQuestion);
  await input().fill(sourceQuestion);
  await page.getByRole('button', { name: '发送', exact: true }).click();
  await awaitResponse(log().getByText(marker, { exact: false }), sourceQuestion);
  await page.getByRole('button', { name: '发送', exact: true }).waitFor({ timeout: 80000 });
  assert.match(await log().getByText(marker, { exact: false }).innerText(), new RegExp(ordinary));
  const sourceVisible = await sourceTiming();
  await page.getByRole('button', { name: '来源 1', exact: true }).click({ timeout: 80000 });
  await page.locator(`[data-message-id="${persistedSource.message_id}"]`).getByText(`The synthetic fixture code is ${marker}.`, { exact: true }).waitFor();
  const sourceReadAt = Date.now();

  await app.close();
  const audit = await readFile(path.join(profile, 'agent-audit.jsonl'), 'utf8');
  assert.equal(audit.includes(key), false, 'Agent diagnostics must omit the provider credential');
  assert.equal(audit.includes(marker), false, 'Agent diagnostics must omit the authorized text');
  assert.equal(audit.includes(ordinary), false, 'Agent diagnostics must omit prompts and replies');
  const events = audit.trim().split('\n').map(line => JSON.parse(line));
  assert.ok(events.some(event => event.kind === 'tool' && event.tool === 'read_selected_messages'
    && event.decision === 'allowed' && event.resultBytes > 0 && Number.isFinite(event.durationMs)));
  assert.ok(events.some(event => event.kind === 'run' && event.state === 'completed'));
  const agentData = path.join(profile, 'agent', owner.user.id);
  const entries = await readdir(agentData, { withFileTypes: true, recursive: true });
  for (const entry of entries) {
    if (!entry.isFile()) continue;
    const recorded = await readFile(path.join(entry.parentPath, entry.name));
    assert.equal(recorded.includes(key), false, 'A runtime file contains the plaintext test key');
    assert.equal(recorded.includes(marker), false, 'A temporary source marker reached persistent runtime files');
  }
  app = await launchApp(env, { userDataDir: profile });
  page = await app.firstWindow();
  await loginUi(page, username, password);
  await page.getByRole('button', { name: 'Agent', exact: true }).click();
  await log().getByText(ordinary, { exact: true }).waitFor({ timeout: 30000 });
  assert.equal(await log().getByText(marker, { exact: false }).count(), 0, 'temporary source reply must not appear in durable history');
  if (process.env.SYNCWAVE_TEST_AGENT_SOURCE_REPORT) {
    await writeFile(process.env.SYNCWAVE_TEST_AGENT_SOURCE_REPORT, JSON.stringify({
      sourceRoomId: room.id, sourceMessageId: persistedSource.message_id,
      sourceReadAt, resumedAt: Date.now(), visibility: { ordinary: ordinaryVisible, source: sourceVisible },
    }));
  }

  const threads = await page.evaluate(() => window.syncwave.agent.list({ cursor: null }));
  assert.equal(threads.data.threads.length, 1);
  const threadId = threads.data.threads[0].id;
  await page.getByRole('button', { name: '删除', exact: true }).click();
  const confirmation = page.getByRole('dialog', { name: '删除 Agent 对话' });
  await confirmation.getByRole('button', { name: '删除', exact: true }).click();
  await confirmation.waitFor({ state: 'detached' });
  assert.deepEqual((await page.evaluate(() => window.syncwave.agent.list({ cursor: null }))).data.threads, []);

  await app.close();
  app = await launchApp(env, { userDataDir: profile });
  page = await app.firstWindow();
  await loginUi(page, username, password);
  await page.getByRole('button', { name: 'Agent', exact: true }).click();
  assert.deepEqual((await page.evaluate(() => window.syncwave.agent.list({ cursor: null }))).data.threads, []);
  const deletedHistory = await page.evaluate(threadId => window.syncwave.agent.history({ threadId, cursor: null }), threadId);
  assert.equal(deletedHistory.ok, false, 'a deleted thread must be inaccessible after reopening');
});
