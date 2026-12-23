import assert from 'node:assert/strict';
import { randomUUID } from 'node:crypto';
import { once } from 'node:events';
import { mkdtemp, readFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import path from 'node:path';
import test from 'node:test';
import { appEnv, launchApp, loginApi, loginUi, registerApi, uniqueSuffix } from './chat-helpers.mjs';

test('packaged ordinary turns use local account history and a tool-free model request', { timeout: 120000 }, async t => {
  assert.ok(process.env.SYNCWAVE_TEST_EXECUTABLE, 'test the dedicated loopback Windows validation package');
  const profile = await mkdtemp(path.join(tmpdir(), 'syncwave-ordinary-agent-'));
  const marker = randomUUID();
  const key = 'sk-syncwave-ordinary-fixture-' + marker;
  const prompts = Array.from({ length: 12 }, (_, index) => `ordinary-user-${index}-${marker}`);
  const answers = prompts.map((_, index) => `ordinary-assistant-${index}-${marker}`);
  const requests = [];
  const closedStream = Promise.withResolvers();
  let failure;
  const server = createServer(async (request, response) => {
    try {
      assert.equal(request.method, 'POST');
      assert.equal(request.url, '/v1/responses');
      assert.ok(request.headers.authorization === 'Bearer ' + key);
      const chunks = [];
      for await (const chunk of request) chunks.push(chunk);
      const body = JSON.parse(Buffer.concat(chunks));
      assert.deepEqual(body.tools, []);
      assert.equal(body.store, false);
      const transcript = body.input
        .filter(item => item.type === 'message' && ['user', 'assistant'].includes(item.role))
        .map(item => [item.role, item.content.map(content => content.text).join('')]);
      const index = prompts.indexOf(transcript.at(-1)?.[1]);
      assert.ok(index >= 0);
      const expected = [];
      const historyCount = index === 11 ? 10 : index;
      for (let previous = Math.max(0, historyCount - 8); previous < historyCount; previous++) {
        expected.push(['user', prompts[previous]], ['assistant', answers[previous]]);
      }
      expected.push(['user', prompts[index]]);
      assert.deepEqual(transcript, expected);
      requests.push(index);
      const id = `ordinary-response-${index}`;
      const item = { type: 'message', id: `ordinary-answer-${index}`, role: 'assistant',
        content: [{ type: 'output_text', text: answers[index] }] };
      const events = [
        { type: 'response.created', response: { id } },
        { type: 'response.output_item.added', item: { ...item, content: [] } },
        { type: 'response.output_text.delta', delta: answers[index] },
        { type: 'response.output_item.done', item },
        { type: 'response.completed', response: { id, usage: {
          input_tokens: 0, output_tokens: 0, total_tokens: 0, input_tokens_details: null, output_tokens_details: null,
        } } },
      ];
      response.writeHead(200, { 'content-type': 'text/event-stream' });
      const frames = events.map(event => `data: ${JSON.stringify(event)}\n\n`);
      if (index === 10) {
        response.once('close', () => closedStream.resolve());
        response.write(frames.slice(0, 3).join(''));
        return;
      }
      response.end(frames.join(''));
    } catch (error) {
      failure = error;
      response.writeHead(500).end();
    }
  });
  server.listen(39296, '127.0.0.1');
  await once(server, 'listening');
  t.after(() => { server.closeAllConnections(); return new Promise(resolve => server.close(resolve)); });

  const owner = 'agent_sqlite_' + uniqueSuffix();
  const other = 'agent_empty_' + uniqueSuffix();
  const password = 'SQLite agent account verification';
  await Promise.all([registerApi(owner, password), registerApi(other, password)]);
  const ownerId = (await loginApi(owner, password)).user.id;
  const env = appEnv();
  delete env.SYNCWAVE_TEST_AGENT_OPENAI_KEY;
  delete env.OPENAI_API_KEY;
  delete env.OPENAI_API_KEY_2;
  let app;
  t.after(async () => { await app?.close().catch(() => {}); });

  async function open() {
    app = await launchApp(env, { userDataDir: profile });
    const page = await app.firstWindow();
    const landing = page.getByRole('heading', { name: '登录', exact: true })
      .or(page.getByRole('heading', { name: '消息', exact: true }));
    await landing.first().waitFor();
    if (await page.getByRole('heading', { name: '登录', exact: true }).isVisible()) await loginUi(page, owner, password);
    await page.evaluate(() => {
      window.ordinaryFixtureEvents = [];
      window.syncwave.agent.onRun(event => window.ordinaryFixtureEvents.push(event));
    });
    return page;
  }

  let page = await open();
  async function call(method, input) {
    return page.evaluate(([method, input]) => window.syncwave.agent[method](input), [method, input]);
  }
  function data(result) {
    assert.ok(result.ok, result.error?.code);
    return result.data;
  }
  async function waitFor(runId, kind) {
    try {
      await page.waitForFunction(({ runId, kind }) => window.ordinaryFixtureEvents.some(
        event => event.runId === runId && event.type === kind), { runId, kind }, { timeout: 15000 });
    } catch (error) {
      throw failure ?? error;
    }
  }
  data(await call('configure', { key, model: 'gpt-5.4-mini' }));
  const threadId = data(await call('create')).id;
  const inputs = prompts.map(text => ({ threadId, text, runId: randomUUID().replaceAll('-', '') }));
  for (const input of inputs.slice(0, 10)) {
    data(await call('submit', input));
    await waitFor(input.runId, 'completed');
  }
  const stopped = inputs[10];
  data(await call('submit', stopped));
  await waitFor(stopped.runId, 'delta');
  data(await call('stop', { threadId, runId: stopped.runId }));
  await waitFor(stopped.runId, 'cancelled');
  let closeTimeout;
  try {
    await Promise.race([closedStream.promise, new Promise((_, reject) => {
      closeTimeout = setTimeout(() => reject(new Error('Stopped provider stream stayed open')), 5000);
    })]);
  } finally { clearTimeout(closeTimeout); }

  await app.close();
  page = await open();
  const recent = data(await call('history', { threadId, cursor: null }));
  const older = data(await call('history', { threadId, cursor: recent.nextCursor }));
  assert.equal(recent.messages.length, 16);
  assert.equal(older.messages.length, 4);
  assert.equal(older.nextCursor, null);
  assert.deepEqual([...older.messages, ...recent.messages].map(({ role, text }) => [role, text]),
    prompts.slice(0, 10).flatMap((text, index) => [['user', text], ['assistant', answers[index]]]));
  data(await call('submit', inputs[0]));
  data(await call('submit', stopped));
  assert.equal((await call('submit', { ...stopped, text: 'different prompt' })).error.code, 'agent_invalid_input');
  data(await call('submit', inputs[11]));
  await waitFor(inputs[11].runId, 'completed');
  assert.deepEqual(requests, Array.from({ length: 12 }, (_, index) => index));
  assert.equal(failure, undefined);

  const created = [threadId];
  for (let index = 0; index < 21; index++) created.push(data(await call('create')).id);
  const firstPage = data(await call('list', { cursor: null }));
  const lastPage = data(await call('list', { cursor: firstPage.nextCursor }));
  assert.equal(firstPage.threads.length, 20);
  assert.equal(lastPage.nextCursor, null);
  assert.deepEqual(new Set([...firstPage.threads, ...lastPage.threads].map(item => item.id)), new Set(created));

  await page.getByRole('button', { name: '设置', exact: true }).click();
  await page.getByRole('dialog').getByRole('button', { name: '退出登录', exact: true }).click();
  await loginUi(page, other, password);
  assert.deepEqual(data(await call('list', { cursor: null })).threads, []);
  assert.equal((await call('history', { threadId, cursor: null })).error.code, 'agent_invalid_input');
  assert.equal((await call('remove', { threadId })).error.code, 'agent_invalid_input');
  await page.getByRole('button', { name: '设置', exact: true }).click();
  await page.getByRole('dialog').getByRole('button', { name: '退出登录', exact: true }).click();
  await loginUi(page, owner, password);

  const sqlite = path.join(profile, 'agent', ownerId, 'conversations.sqlite3');
  const contents = await readFile(sqlite);
  assert.ok(contents.includes(prompts[0]) && contents.includes(answers[11]));
  assert.ok(!contents.includes(prompts[10]) && !contents.includes(answers[10]) && !contents.includes(key));
  data(await call('remove', { threadId }));
  assert.equal((await call('history', { threadId, cursor: null })).error.code, 'agent_invalid_input');
  await app.close();
  app = undefined;
  assert.ok(!(await readFile(sqlite)).includes(prompts[0]));
  console.log(JSON.stringify({ toolFreeRequests: requests.length, recoveredTurns: 10,
    boundedRoleHistory: true, restartDidNotReplay: true, stoppedStreamClosed: true,
    paginatedThreads: created.length, accountIsolation: true, atomicDelete: true }));
});
