import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { mkdir, open, readFile } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { observeAgentProcesses } from './agent-process-observer.mjs';
import { observeRelayQuota } from './agent-model-quota.mjs';

const loadTest = fileURLToPath(new URL('./agent-workspace-load.e2e.mjs', import.meta.url));
const sourceTest = fileURLToPath(new URL('./agent-workspace-provider.e2e.mjs', import.meta.url));

async function runTest(file, resultVariable, resultPath, logPath, reportPid) {
  let output;
  try {
    output = await open(logPath, 'wx');
    const env = { ...process.env, [resultVariable]: resultPath };
    delete env.SYNCWAVE_TEST_AGENT_EXPECT_AUTH_FAILURE;
    const child = spawn(process.execPath, ['--test', file], {
      env, windowsHide: true, stdio: ['ignore', output.fd, output.fd],
    });
    reportPid(child.pid);
    const exit = await new Promise(resolve => {
      child.once('error', () => resolve({ code: null, reason: 'spawn_failed' }));
      child.once('exit', (code, signal) => resolve({ code, signal }));
    });
    try {
      return { exit, data: JSON.parse(await readFile(resultPath, 'utf8')) };
    } catch (error) {
      if (exit.code === 0 || error.code !== 'ENOENT') throw error;
      return { exit };
    }
  } finally {
    reportPid(undefined);
    await output?.close();
  }
}

export async function observeRealAgent(reportPath, startedAt, endsAt) {
  assert.ok(process.env.SYNCWAVE_TEST_EXECUTABLE, 'use a staged Windows package for mixed Agent load');
  assert.ok(process.env.SYNCWAVE_TEST_AGENT_OPENAI_KEY && process.env.SYNCWAVE_TEST_AGENT_MODEL,
    'mixed load requires an authorized model and valid trial key');
  await mkdir(path.dirname(reportPath), { recursive: true });
  const providerQuota = process.env.SYNCWAVE_TEST_AGENT_RELAY_QUOTA === '1'
    ? await observeRelayQuota(process.env.SYNCWAVE_TEST_AGENT_OPENAI_KEY, process.env.SYNCWAVE_TEST_AGENT_MODEL)
    : { status: 'not_requested' };
  const loadPid = Promise.withResolvers();
  const sourcePid = Promise.withResolvers();
  const resources = Promise.all([loadPid.promise, sourcePid.promise]).then(roots =>
    observeAgentProcesses(roots, process.env.SYNCWAVE_TEST_EXECUTABLE, reportPath + '.agent-resources.jsonl', endsAt));
  const [load, source, processResources] = await Promise.all([
    runTest(loadTest, 'SYNCWAVE_TEST_AGENT_LOAD_REPORT', reportPath + '.agent-load.json', reportPath + '.agent-load.log', loadPid.resolve),
    runTest(sourceTest, 'SYNCWAVE_TEST_AGENT_SOURCE_REPORT', reportPath + '.agent-source.json', reportPath + '.agent-source.log', sourcePid.resolve),
    resources,
  ]);
  const inside = time => Number.isFinite(time) && time >= startedAt && time <= endsAt;
  const terminalByPhase = { serial: 'completed', parallel: 'completed', interrupted: 'cancelled' };
  const overlap = Object.fromEntries(Object.entries(terminalByPhase).map(([name, finish]) => {
    const rows = load.data?.[name] ?? [];
    return [name, rows.filter(row => row.finish === finish && Number.isFinite(row.firstDeltaMs)
      && inside(row.startedAt) && inside(row.startedAt + row.elapsedMs)).length];
  }));
  const sourceRead = inside(source.data?.sourceReadAt);
  const resumed = inside(source.data?.resumedAt);
  return {
    passed: load.exit.code === 0 && source.exit.code === 0 && sourceRead && resumed
      && Object.values(overlap).every(count => count > 0),
    loadExit: load.exit,
    sourceExit: source.exit,
    overlap,
    sourceRead,
    resumed,
    processResources,
    providerQuota,
  };
}
