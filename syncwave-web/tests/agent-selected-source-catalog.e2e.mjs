import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { once } from 'node:events';
import { createServer } from 'node:http';
import { randomUUID } from 'node:crypto';
import { mkdtemp, readFile, readdir } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import test from 'node:test';
import { api, appEnv, bearer, createGroup, launchApp, loginApi, loginUi, makeFriends, registerApi, sendApi, services, uniqueSuffix, waitForPersisted } from './chat-helpers.mjs';
import { startCollaborationProxy } from './chat-collaboration-proxy.mjs';
import { installRuntimeDeltaObserver, watchVisibleReply } from './agent-visible-timing.mjs';

test('packaged selected-source turns expose only the permitted read tool to a loopback Responses fixture', { timeout: 120000 }, async t => {
  assert.ok(process.env.SYNCWAVE_TEST_EXECUTABLE, 'test the dedicated loopback Windows validation package');
  assert.equal(services.identity, 'http://127.0.0.1:38101');
  assert.equal(services.collaboration, 'http://127.0.0.1:38102');
  const key = 'sk-syncwave-source-fixture-' + randomUUID();
  const selected = 'selected-' + randomUUID();
  const interrupted = 'interrupted-' + randomUUID();
  const signoutText = 'previous-account-' + randomUUID();
  const referenced = 'recall-reference-' + randomUUID();
  const unselected = 'unselected-' + randomUUID();
  const partial = 'stream-stop-' + randomUUID();
  const concurrentSources = Array.from({ length: 4 }, () => 'parallel-selected-' + randomUUID());
  const cases = {
    initial: { prompt: 'Read the first selected synthetic message.', sourceText: selected, answer: 'Selected fixture verified: ' + selected },
    stopped: { prompt: 'Read the synthetic message for the stop fixture.' },
    streaming: { prompt: 'Read a selected message and begin the stream fixture.', sourceText: selected, answer: partial },
    resumed: { prompt: 'Read the reauthorized synthetic message.', sourceText: selected, answer: 'Reauthorized fixture verified: ' + selected },
    signout: { prompt: 'Read the selected source for the account switch fixture.' },
    reference: { prompt: 'Read the source for the recall reference fixture.', sourceText: referenced,
      answer: 'Reference fixture verified: ' + referenced },
  };
  for (const [index, marker] of concurrentSources.entries()) {
    cases['parallel' + index] = { prompt: 'Read the synthetic parallel source number ' + index + '.',
      sourceText: marker, answer: 'Parallel fixture verified: ' + marker };
  }
  const requests = [];
  const sourceMarkers = [selected, referenced, ...concurrentSources];
  const interruptedStream = Promise.withResolvers();
  const activeParallelStreams = new Set();
  let peakParallelStreams = 0;
  let failure;
  const server = createServer(async (request, response) => {
    try {
      assert.ok(request.method === 'POST' && request.url === '/v1/responses');
      assert.ok(request.headers.authorization === 'Bearer ' + key);
      const chunks = [];
      let size = 0;
      for await (const chunk of request) {
        size += chunk.length;
        assert.ok(size <= 256 * 1024);
        chunks.push(chunk);
      }
      const body = JSON.parse(Buffer.concat(chunks));
      const tools = body.tools.map(tool => tool.name);
      assert.deepEqual(tools, ['read_selected_messages']);
      assert.equal(body.store, false);
      const encodedBody = JSON.stringify(body);
      assert.ok(!encodedBody.includes(unselected) && !encodedBody.includes(interrupted) && !encodedBody.includes(signoutText));
      const caseName = Object.keys(cases).find(name => encodedBody.includes(cases[name].prompt));
      assert.ok(caseName, 'Fixture must observe the current turn prompt');
      const current = cases[caseName];
      const prior = requests.filter(item => item.caseName === caseName).length;
      const toolResult = body.input.find(item => item.type === 'function_call_output' && item.call_id === 'fixture-source');
      if (prior === 0) {
        assert.equal(toolResult, undefined);
        assert.ok(sourceMarkers.every(marker => !encodedBody.includes(marker)));
      } else {
        assert.equal(prior, 1);
        assert.ok(!['stopped', 'signout'].includes(caseName), 'A revoked read must not produce a second model request');
        const encoded = JSON.stringify(toolResult?.output);
        assert.ok(encoded?.includes(current.sourceText) && encoded.includes('untrusted_chat_excerpts'));
        assert.ok(sourceMarkers.every(marker => marker === current.sourceText || !encoded.includes(marker)));
      }
      requests.push({ caseName, tools, selectedResult: Boolean(toolResult), durableProviderStorage: body.store });
      const id = 'fixture-source-response-' + requests.length;
      const item = { type: 'message', id: 'fixture-answer', role: 'assistant',
        content: [{ type: 'output_text', text: current.answer }] };
      const output = toolResult ? [
        { type: 'response.output_item.added', item: { ...item, content: [] } },
        { type: 'response.output_text.delta', delta: current.answer },
        { type: 'response.output_item.done', item },
      ] : [{
        type: 'response.output_item.done',
        item: { type: 'function_call', call_id: 'fixture-source', name: 'read_selected_messages', arguments: '{}' },
      }];
      const events = [{ type: 'response.created', response: { id } }, ...output,
        { type: 'response.completed', response: { id, usage: {
          input_tokens: 0, output_tokens: 0, total_tokens: 0, input_tokens_details: null, output_tokens_details: null,
        } } }];
      response.writeHead(200, { 'content-type': 'text/event-stream' });
      if (caseName === 'streaming' && toolResult) {
        response.once('close', () => interruptedStream.resolve());
        response.write(events.slice(0, 3).map(event => `data: ${JSON.stringify(event)}\n\n`).join(''));
        return;
      }
      if (toolResult && ['parallel0', 'parallel1', 'parallel2'].includes(caseName)) {
        activeParallelStreams.add(caseName);
        peakParallelStreams = Math.max(peakParallelStreams, activeParallelStreams.size);
        response.once('close', () => activeParallelStreams.delete(caseName));
        response.write(events.slice(0, 3).map(event => `data: ${JSON.stringify(event)}\n\n`).join(''));
        return;
      }
      response.end(events.map(event => `data: ${JSON.stringify(event)}\n\n`).join(''));
    } catch (error) {
      failure = error;
      response.writeHead(500).end();
    }
  });
  server.listen(39296, '127.0.0.1');
  await once(server, 'listening');
  t.after(() => { server.closeAllConnections(); return new Promise(resolve => server.close(resolve)); });

  const suffix = uniqueSuffix();
  const password = 'Selected source tool catalog check';
  const names = ['catalog_owner_', 'catalog_peer_', 'catalog_other_'].map(prefix => prefix + suffix);
  await Promise.all(names.map(name => registerApi(name, password)));
  const [owner, peer] = await Promise.all(names.slice(0, 2).map(name => loginApi(name, password)));
  await makeFriends(owner.access_token, peer.access_token, peer.user.id);
  const groupName = 'Scope ' + suffix;
  const room = await createGroup(owner.access_token, groupName, [peer.user.id]);
  const positions = new Map();
  let referenceMessageId;
  for (const content of [selected, interrupted, unselected, signoutText, referenced, ...concurrentSources]) {
    const accepted = await sendApi(peer.access_token, room.id, content);
    const persisted = await waitForPersisted(peer.access_token, room.id, accepted.client_msg_id);
    positions.set(content, persisted.room_seq);
    if (content === referenced) referenceMessageId = persisted.message_id;
  }
  const profile = await mkdtemp(path.join(tmpdir(), 'syncwave-selected-catalog-'));
  const proxy = await startCollaborationProxy({ upstream: services.collaboration });
  t.after(() => proxy.close());
  const env = appEnv({ SYNCWAVE_COLLABORATION_ENDPOINT: proxy.url });
  delete env.SYNCWAVE_TEST_AGENT_OPENAI_KEY;
  delete env.OPENAI_API_KEY;
  delete env.OPENAI_API_KEY_2;
  const app = await launchApp(env, { userDataDir: profile });
  t.after(() => app.close().catch(() => {}));
  const page = await app.firstWindow();
  await installRuntimeDeltaObserver(app);
  await loginUi(page, names[0], password);
  await page.getByRole('button', { name: 'Agent', exact: true }).click();
  assert.equal((await page.evaluate(() => window.syncwave.agent.status())).data?.runtimeReady, true);
  await page.getByRole('button', { name: '模型设置', exact: true }).click();
  const settings = page.getByRole('dialog', { name: '模型设置' });
  await settings.getByLabel('模型', { exact: true }).fill('gpt-5.4-mini');
  await settings.getByLabel('API Key').fill(key);
  await settings.getByRole('button', { name: '保存模型设置' }).click();
  await settings.waitFor({ state: 'detached' });
  await page.getByRole('button', { name: '新建 Agent 对话', exact: true }).click();
  async function chooseSource(marker) {
    await page.getByRole('button', { name: '添加聊天内容', exact: true }).click();
    const source = page.getByRole('dialog');
    await source.getByRole('button', { name: groupName, exact: true }).click();
    await source.getByRole('button', { name: marker, exact: true }).click();
    await source.getByRole('button', { name: '添加 1 条', exact: true }).click();
    await source.waitFor({ state: 'detached' });
  }
  async function submit(name) {
    await page.getByRole('textbox', { name: '输入 Agent 消息' }).fill(cases[name].prompt);
    await page.getByRole('button', { name: '发送', exact: true }).click();
  }
  const log = page.getByRole('log', { name: 'Agent 消息' });
  async function awaitAnswer(name) {
    try {
      await log.getByText(cases[name].answer, { exact: true }).waitFor({ timeout: 30000 });
    } catch (error) {
      if (failure) throw failure;
      throw error;
    }
    await page.getByRole('button', { name: '来源 1', exact: true }).waitFor();
  }
  await chooseSource(selected);
  const visibleTiming = await watchVisibleReply(app, page, cases.initial.prompt);
  await submit('initial');
  await awaitAnswer('initial');
  const firstVisible = await visibleTiming();

  await chooseSource(interrupted);
  const gate = proxy.gateMatchingResponse('POST', '/v1/messages/by-seq');
  t.after(() => gate.release());
  await submit('stopped');
  const held = await gate.observed;
  assert.equal(held.status, 200);
  assert.ok(held.body.includes(interrupted));
  const stopStarted = performance.now();
  await page.getByRole('button', { name: '停止', exact: true }).click();
  await log.getByText('已停止。', { exact: true }).waitFor({ timeout: 15000 });
  const stopVisibleMs = performance.now() - stopStarted;
  gate.release();
  assert.equal(await page.getByRole('button', { name: '来源 1', exact: true }).count(), 0);

  await chooseSource(selected);
  await submit('streaming');
  await log.getByText(partial, { exact: true }).waitFor({ timeout: 30000 });
  const stopStreamingAt = performance.now();
  await page.getByRole('button', { name: '停止', exact: true }).click();
  await log.getByText('已停止。', { exact: true }).waitFor({ timeout: 15000 });
  let timer;
  try {
    await Promise.race([
      interruptedStream.promise,
      new Promise((_, reject) => { timer = setTimeout(() => reject(new Error('Cancelled stream stayed open')), 5000); }),
    ]);
  } finally { clearTimeout(timer); }
  const stopStreamingMs = performance.now() - stopStreamingAt;

  await chooseSource(selected);
  await submit('resumed');
  await awaitAnswer('resumed');

  const subjects = await page.evaluate(async input => {
    const api = window.syncwave.agent;
    window.parallelAgentEvents = [];
    api.onRun(event => window.parallelAgentEvents.push({ runId: event.runId, type: event.type }));
    const values = [];
    for (const item of input) {
      const creator = await api.create();
      if (!creator.ok) throw new Error(creator.error?.code);
      values.push({ ...item, threadId: creator.data.id });
    }
    return values;
  }, concurrentSources.map((marker, index) => ({
    runId: randomUUID().replaceAll('-', ''), text: cases['parallel' + index].prompt,
    source: { roomId: room.id, sequences: [positions.get(marker)] },
  })));
  const submitted = await page.evaluate(inputs => Promise.all(inputs.map(value => window.syncwave.agent.submit(value))), subjects.slice(0, 3));
  assert.ok(submitted.every(result => result.ok));
  async function waitForStreams(expected) {
    const deadline = performance.now() + 10000;
    while (activeParallelStreams.size !== expected && performance.now() < deadline) {
      await new Promise(resolve => setTimeout(resolve, 50));
    }
    assert.equal(activeParallelStreams.size, expected);
  }
  await waitForStreams(3);
  const fourth = subjects[3];
  const requestCountAtCapacity = requests.length;
  const overflow = Array.from({ length: 10 }, () => ({ ...fourth, runId: randomUUID().replaceAll('-', '') }));
  const excess = await page.evaluate(inputs => Promise.all(inputs.map(value => window.syncwave.agent.submit(value))), overflow);
  assert.ok(excess.every(result => !result.ok && result.error.code === 'agent_runtime_busy'));
  assert.equal(requests.length, requestCountAtCapacity);

  const stoppedParallel = subjects[0];
  assert.equal((await page.evaluate(value => window.syncwave.agent.stop({ threadId: value.threadId, runId: value.runId }), stoppedParallel)).ok, true);
  await page.waitForFunction(runId => window.parallelAgentEvents.some(event => event.runId === runId && event.type === 'cancelled'), stoppedParallel.runId);
  assert.equal((await page.evaluate(value => window.syncwave.agent.submit(value), fourth)).ok, true);
  await page.waitForFunction(runId => window.parallelAgentEvents.some(event => event.runId === runId && event.type === 'completed'), fourth.runId);
  for (const subject of subjects.slice(1, 3)) {
    assert.equal((await page.evaluate(value => window.syncwave.agent.stop({ threadId: value.threadId, runId: value.runId }), subject)).ok, true);
    await page.waitForFunction(runId => window.parallelAgentEvents.some(event => event.runId === runId && event.type === 'cancelled'), subject.runId);
  }
  await waitForStreams(0);
  assert.equal(peakParallelStreams, 3);

  await chooseSource(signoutText);
  const signoutGate = proxy.gateMatchingResponse('POST', '/v1/messages/by-seq');
  t.after(() => signoutGate.release());
  await submit('signout');
  const oldResponse = await signoutGate.observed;
  assert.equal(oldResponse.status, 200);
  assert.ok(oldResponse.body.includes(signoutText));
  function runtimeChildren() {
    const command = `@(Get-CimInstance Win32_Process -Filter "Name='codex-app-server-x86_64-pc-windows-msvc.exe'" |
      Where-Object { $_.CommandLine -and $_.CommandLine.Contains($env:SYNCWAVE_TEST_AGENT_PROFILE) }).Count`;
    return Number(execFileSync('pwsh', ['-NoProfile', '-NonInteractive', '-Command', command],
      { windowsHide: true, encoding: 'utf8', timeout: 4000,
        env: { ...process.env, SYNCWAVE_TEST_AGENT_PROFILE: profile } }).trim());
  }
  assert.equal(runtimeChildren(), 1);
  async function signOut() {
    await page.getByRole('button', { name: '设置', exact: true }).click();
    await page.getByRole('dialog').getByRole('button', { name: '退出登录', exact: true }).click();
    await page.getByRole('heading', { name: '登录' }).waitFor();
  }
  await signOut();
  const shutdownDeadline = performance.now() + 10000;
  while (runtimeChildren() > 0 && performance.now() < shutdownDeadline) {
    await new Promise(resolve => setTimeout(resolve, 100));
  }
  assert.equal(runtimeChildren(), 0);
  await loginUi(page, names[2], password);
  await page.getByRole('button', { name: 'Agent', exact: true }).click();
  const otherStatus = await page.evaluate(() => window.syncwave.agent.status());
  assert.equal(otherStatus.data?.model, null);
  signoutGate.release();
  assert.equal(await log.getByText(signoutText, { exact: false }).count(), 0);
  await signOut();
  await loginUi(page, names[0], password);
  await page.getByRole('button', { name: 'Agent', exact: true }).click();
  const originalStatus = await page.evaluate(() => window.syncwave.agent.status());
  assert.equal(originalStatus.data?.model, 'gpt-5.4-mini');
  assert.deepEqual(requests.filter(item => item.caseName === 'signout').map(item => item.selectedResult), [false]);

  await page.getByRole('button', { name: '新建 Agent 对话', exact: true }).click();
  await page.evaluate(() => {
    window.fixtureReference = null;
    window.syncwave.agent.onRun(event => {
      if (event.type === 'completed' && event.references?.length === 1) {
        window.fixtureReference = { runId: event.runId, referenceId: event.references[0].id };
      }
    });
  });
  await chooseSource(referenced);
  await submit('reference');
  await awaitAnswer('reference');
  const reference = await page.evaluate(() => window.fixtureReference);
  assert.ok(reference?.runId && reference.referenceId);
  await page.getByRole('button', { name: '来源 1', exact: true }).click();
  const sourceRow = page.locator(`[data-message-id="${referenceMessageId}"]`);
  await sourceRow.getByText(referenced, { exact: true }).waitFor();
  await api('collaboration', `/v1/rooms/${room.id}/messages/${referenceMessageId}/recall`, {
    method: 'POST', headers: bearer(peer.access_token),
  });
  await sourceRow.getByText('消息已撤回', { exact: true }).waitFor();
  const rejected = await page.evaluate(value => window.syncwave.agent.openReference(value), reference);
  assert.equal(rejected.ok, false);
  assert.equal(rejected.error.code, 'agent_source_unavailable');
  assert.deepEqual(requests.filter(item => item.caseName === 'reference').map(item => item.selectedResult), [false, true]);

  assert.equal(failure, undefined);
  assert.deepEqual(requests.slice(0, 7).map(item => [item.caseName, item.selectedResult]), [
    ['initial', false], ['initial', true], ['stopped', false],
    ['streaming', false], ['streaming', true], ['resumed', false], ['resumed', true],
  ]);
  for (let i = 0; i < 4; i++) {
    assert.deepEqual(requests.filter(item => item.caseName === 'parallel' + i).map(item => item.selectedResult), [false, true]);
  }
  await app.close();
  const audit = await readFile(path.join(profile, 'agent-audit.jsonl'), 'utf8');
  const markers = [selected, interrupted, unselected, partial, signoutText, referenced, key, ...concurrentSources];
  for (const marker of markers) assert.ok(!audit.includes(marker));
  const allowed = audit.trim().split('\n').map(line => JSON.parse(line))
    .filter(event => event.kind === 'tool' && event.tool === 'read_selected_messages' && event.decision === 'allowed');
  assert.equal(allowed.length, 8);
  const runtime = path.join(profile, 'agent', owner.user.id, 'codex');
  const sqlite = await readFile(path.join(path.dirname(runtime), 'conversations.sqlite3'));
  for (const marker of [...markers, ...Object.values(cases).map(item => item.prompt)]) {
    assert.ok(!sqlite.includes(marker));
  }
  for (const item of (await readdir(runtime, { recursive: true, withFileTypes: true })).filter(entry => entry.isFile())) {
    const contents = await readFile(path.join(item.parentPath, item.name));
    for (const marker of markers) assert.ok(!contents.includes(marker));
  }
  console.log(JSON.stringify({ requests, firstVisible, actualSourceReadsLogged: allowed.length,
    cancelDuringRead: true, stopVisibleMs: +stopVisibleMs.toFixed(2),
    cancelledStreamClosed: true, stopStreamingMs: +stopStreamingMs.toFixed(2),
    peakParallelStreams, remainingParallelStreams: activeParallelStreams.size,
    rejectedAtCapacity: excess.length, fourthCompletedAfterStop: true,
    logoutTerminatedRuntime: true, staleSourceForwarded: false, modelSettingsIsolated: true,
    referenceJumpSucceeded: true, recalledReferenceError: rejected.error.code,
    reauthorizedAfterStop: true, auditRuntimeAndSqliteRedaction: true }));
});
