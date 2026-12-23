import assert from 'node:assert/strict';
import { randomBytes } from 'node:crypto';
import { mkdtemp, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import test from 'node:test';
import { appEnv, launchApp, loginUi, registerApi, uniqueSuffix } from './chat-helpers.mjs';
import { installRuntimeDeltaObserver, watchVisibleReply } from './agent-visible-timing.mjs';

const rejectedAttempts = 10;
const serialRuns = 20;
// One conversation is visible on the normal single-window surface. Observe
// one foreground reply in each three-session run, with two real other turns.
const parallelBatches = 20;
const interruptedRuns = 20;
const keyForRun = () => randomBytes(16).toString('hex');

function percentiles(values) {
  const sorted = [...values].sort((a, b) => a - b);
  const at = percentile => Math.round(sorted[Math.ceil(percentile * sorted.length) - 1] * 100) / 100;
  return { count: sorted.length, p50: at(0.50), p95: at(0.95), p99: at(0.99) };
}

async function sample(page, inputs, overflow, foreground) {
  return page.evaluate(async ({ inputs, overflow, foreground }) => {
    const api = window.syncwave.agent;
    const entries = new Map(inputs.map(input => [input.runId, { start: performance.now(), startedAt: Date.now(), seq: 0 }]));
    let resolveTerminal;
    let rejectTerminal;
    const terminal = new Promise((resolve, reject) => { resolveTerminal = resolve; rejectTerminal = reject; });
    const stopRequests = [];
    let sequenceError;
    let foregroundRunId;
    const unsubscribe = api.onRun(event => {
      if (event.type === 'started' && foreground && event.threadId === foreground.threadId && !foregroundRunId) {
        foregroundRunId = event.runId;
      }
      const inputId = event.runId === foregroundRunId ? foreground.runId : event.runId;
      const row = entries.get(inputId);
      if (!row) return;
      const now = performance.now();
      if (event.seq !== row.seq + 1 || row.finish) {
        sequenceError = new Error('Unexpected Agent event sequence');
        rejectTerminal(sequenceError);
        return;
      }
      row.seq = event.seq;
      if (event.type === 'started') row.localStartMs = now - row.start;
      if (event.type === 'delta' && row.firstDeltaMs === undefined && event.text.length > 0) {
        row.firstDeltaMs = now - row.start;
        const input = inputs.find(item => item.runId === inputId);
        if (input.interrupt) {
          row.stopAt = now;
          stopRequests.push(api.stop({ threadId: event.threadId, runId: event.runId }).then(result => {
            row.stopAcceptedMs = performance.now() - now;
            if (!result.ok) rejectTerminal(new Error('Agent rejected stop'));
          }, rejectTerminal));
        }
      }
      if (['completed', 'cancelled', 'failed'].includes(event.type)) {
        row.finish = event.type;
        row.elapsedMs = now - row.start;
        if (row.stopAt !== undefined) row.stopTerminalMs = now - row.stopAt;
        if ([...entries.values()].every(item => item.finish)) resolveTerminal();
      }
    });
    const timeout = setTimeout(() => rejectTerminal(new Error('Agent did not reach a terminal event')), 185000);
    try {
      const form = foreground ? document.querySelector('textarea[aria-label="输入 Agent 消息"]')?.form : null;
      const button = form?.querySelector('button[type="submit"]');
      if (foreground && (!form || !button || button.disabled)) throw new Error('Agent composer is not ready');
      const submits = inputs.map(({ threadId, runId, text }) =>
        runId === foreground?.runId ? null : api.submit({ threadId, runId, text }));
      if (foreground) form.requestSubmit(button);
      const excess = Promise.all(overflow.map(input => api.submit(input)));
      const [, accepted, rejected] = await Promise.all([terminal, Promise.all(submits), excess]);
      await Promise.all(stopRequests);
      if (stopRequests.length) await new Promise(resolve => setTimeout(resolve, 250));
      if (sequenceError) throw sequenceError;
      return {
        samples: [...entries.values()].map(row => ({
          finish: row.finish, startedAt: row.startedAt, localStartMs: row.localStartMs, firstDeltaMs: row.firstDeltaMs,
          elapsedMs: row.elapsedMs, stopAcceptedMs: row.stopAcceptedMs, stopTerminalMs: row.stopTerminalMs,
        })),
        accepted: accepted.map(result => !result || result.ok ? 'accepted' : result.error.code),
        rejected: rejected.map(result => result.ok ? 'accepted' : result.error.code),
      };
    } finally {
      clearTimeout(timeout);
      unsubscribe();
    }
  }, { inputs, overflow, foreground });
}

test('real provider stays bounded across serial, three-session and stopped turns', { timeout: 2700000 }, async t => {
  const key = process.env.SYNCWAVE_TEST_AGENT_OPENAI_KEY;
  const model = process.env.SYNCWAVE_TEST_AGENT_MODEL;
  assert.ok(key && model, 'provide an authorized test API key and available Codex model explicitly');
  const username = `agent_load_${uniqueSuffix()}`;
  const password = `Agent-load-${randomBytes(12).toString('hex')}`;
  const actor = await registerApi(username, password);
  const profile = await mkdtemp(path.join(tmpdir(), 'syncwave-agent-load-'));
  const env = appEnv();
  for (const name of ['SYNCWAVE_TEST_AGENT_OPENAI_KEY', 'OPENAI_API_KEY', 'OPENAI_API_KEY_2']) delete env[name];
  const app = await launchApp(env, { userDataDir: profile });
  t.after(async () => {
    try {
      await app.close();
    } finally {
      await rm(path.join(profile, 'agent', actor.user.id, 'credential.v1'), { force: true });
    }
  });
  const page = await app.firstWindow();
  await installRuntimeDeltaObserver(app);
  await loginUi(page, username, password);
  await page.getByRole('button', { name: 'Agent', exact: true }).click();
  const status = await page.evaluate(() => window.syncwave.agent.status());
  assert.ok(status.ok && status.data.runtimeReady, 'the pinned runtime is unavailable');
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
  const composer = page.getByRole('textbox', { name: '输入 Agent 消息' });
  await composer.waitFor();
  const setup = await page.evaluate(async () => {
    const agent = window.syncwave.agent;
    const list = await agent.list({ cursor: null });
    if (!list.ok || list.data.threads.length !== 1) throw new Error('Could not identify foreground Agent session');
    const ids = [list.data.threads[0].id];
    for (let index = 0; index < 3; index += 1) {
      const thread = await agent.create();
      if (!thread.ok) throw new Error('Could not create Agent session');
      ids.push(thread.data.id);
    }
    return ids;
  });
  const fixture = (threadId, interrupt = false) => {
    const runId = keyForRun();
    const marker = '馆藏 ' + runId.slice(0, 8);
    return {
      threadId, runId, interrupt,
      text: interrupt
        ? '请用“' + marker + '”作为新文章的首行，然后直接写一篇约 2500 字的公共图书馆建筑说明。'
        : '以“' + marker + '”开头，用两句简短的中文解释图书馆目录的用途。',
    };
  };
  const evidence = { serial: [], parallel: [], interrupted: [], overflow: [] };

  async function record(name, input, overflow = []) {
    const foreground = name === 'interrupted' ? null : input[0];
    if (foreground) await composer.fill(foreground.text);
    const visible = foreground ? await watchVisibleReply(app, page, foreground.text, foreground.threadId) : null;
    const outcome = await sample(page, input, overflow, foreground);
    evidence[name].push(...outcome.samples);
    evidence.overflow.push(...outcome.rejected);
    assert.deepEqual(outcome.accepted, input.map(() => 'accepted'));
    assert.deepEqual(outcome.rejected, overflow.map(() => 'agent_runtime_busy'));
    for (const row of outcome.samples) {
      assert.equal(row.finish, name === 'interrupted' ? 'cancelled' : 'completed');
      assert.ok(Number.isFinite(row.firstDeltaMs));
      assert.ok(Number.isFinite(row.localStartMs));
    }
    if (name === 'parallel') {
      assert.ok(Math.max(...outcome.samples.map(row => row.localStartMs)) <
        Math.min(...outcome.samples.map(row => row.elapsedMs)), 'all three turns must overlap');
    }
    if (visible) Object.assign(outcome.samples[0], await visible());
  }

  try {
    for (let index = 0; index < serialRuns; index += 1) await record('serial', [fixture(setup[0])]);
    for (let index = 0; index < parallelBatches; index += 1) {
      const extra = index === 0 ? Array.from({ length: rejectedAttempts }, () => ({
        threadId: setup[3], runId: keyForRun(), text: '请回复一。',
      })) : [];
      await record('parallel', setup.slice(0, 3).map(id => fixture(id)), extra);
    }
    for (let index = 0; index < interruptedRuns; index += 1) await record('interrupted', [fixture(setup[0], true)]);
    const cancelled = percentiles(evidence.interrupted.map(row => row.stopAcceptedMs));
    assert.ok(cancelled.p99 <= 500, `local stop acceptance P99 ${cancelled.p99} ms`);
    assert.deepEqual(await page.evaluate(async ids => {
      const result = [];
      for (const threadId of ids) result.push((await window.syncwave.agent.remove({ threadId })).ok);
      return result;
    }, setup), [true, true, true, true]);
  } finally {
    const metrics = Object.fromEntries(['serial', 'parallel', 'interrupted'].map(name => {
      const rows = evidence[name];
      const fields = ['localStartMs', 'firstDeltaMs', 'runtimeFirstDeltaMs', 'runtimeToRendererMs',
        'rendererToVisibleFrameMs', 'elapsedMs', 'stopAcceptedMs', 'stopTerminalMs'];
      return [name, Object.fromEntries(fields.flatMap(field => {
        const samples = rows.map(row => row[field]).filter(Number.isFinite);
        return samples.length ? [[field, percentiles(samples)]] : [];
      }))];
    }));
    const report = { metrics, ...evidence };
    if (process.env.SYNCWAVE_TEST_AGENT_LOAD_REPORT) {
      await writeFile(process.env.SYNCWAVE_TEST_AGENT_LOAD_REPORT, JSON.stringify(report, null, 2));
    }
    console.log(JSON.stringify({ metrics, overflow: evidence.overflow }));
  }
});
