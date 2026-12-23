import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdir, open, readFile, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';
import { requestFixtureJetStream } from './chat-native-jetstream.mjs';
import { connectPostgresObserver } from './chat-capacity-observer.mjs';

const output = process.env.SYNCWAVE_CAPACITY_PAIR_OUTPUT;
const rates = process.env.SYNCWAVE_CAPACITY_DIAGNOSTIC_RATES;
const port = Number(process.env.SYNCWAVE_CAPACITY_NATS_PORT);
const password = process.env.SYNCWAVE_CAPACITY_NATS_PASSWORD;
assert.ok(output && path.isAbsolute(output), 'provide an absolute evidence directory');
assert.match(process.env.SYNCWAVE_CAPACITY_DIAGNOSTIC_ROOM ?? '', /^[1-9][0-9]{0,18}$/);
assert.match(rates ?? '', /^[1-9][0-9]*(,[1-9][0-9]*)*$/);
assert.equal(port, 38222, 'use the named Windows isolation broker');
assert.ok(password);

const load = fileURLToPath(new URL('./chat-capacity-v5.mjs', import.meta.url));
const streams = ['SYNCWAVE_MESSAGE_TO_REDIS', 'SYNCWAVE_MESSAGE_TO_PUSH',
  'SYNCWAVE_MESSAGE_TO_PERSIST', 'SYNCWAVE_NOTIFICATION_FANOUT'];
const fields = {
  workerQueue: ['senderEnqueuedAtMs', 'startedAtMs'],
  requestCreation: ['startedAtMs', 'transportRequestCreatedAtMs'],
  dispatch: ['transportRequestCreatedAtMs', 'transportSendHeadersAtMs'],
  transportToResponseHeaders: ['transportSendHeadersAtMs', 'transportResponseHeadersAtMs'],
  responseHeadersToFetch: ['transportResponseHeadersAtMs', 'responseHeadersObservedAtMs'],
  decodeAck: ['responseHeadersObservedAtMs', 'acceptedAtMs'],
};

function distribution(values) {
  if (!values.length) return null;
  values.sort((a, b) => a - b);
  return Object.fromEntries([50, 95, 99].map(p => [`p${p}`, +values[Math.ceil(values.length * p / 100) - 1].toFixed(2)]));
}

function measurePhases(report) {
  return report.phases.map(phase => {
    const raw = report.endpointTimings?.[phase.phase]?.messages ?? [];
    const complete = raw.filter(row => Object.values(fields).every(pair => pair.every(key => Number.isFinite(row[key]))));
    const sent = complete.map(row => row.transportSendHeadersAtMs);
    const span = sent.length >= 2 ? Math.max(...sent) - Math.min(...sent) : 0;
    const stageTimingMs = Object.fromEntries(Object.entries(fields).map(([name, [start, end]]) =>
      [name, distribution(complete.map(row => row[end] - row[start]))]));
    return { ...phase, timingSamples: complete.length,
      actualTransportSendsPerSecond: span > 0 ? +((sent.length - 1) * 1000 / span).toFixed(2) : null,
      stageTimingMs };
  });
}

async function observeIdle(postgres) {
  for (let attempt = 0; attempt <= 20; attempt++) {
    const queues = await Promise.all(streams.map(async name => {
      const reply = await requestFixtureJetStream(port, password, `$JS.API.CONSUMER.LIST.${name}`, {});
      assert.ok(!reply.error && reply.total > 0 && reply.consumers?.length === reply.total, 'fixture consumer list incomplete');
      return { name, pending: reply.consumers.reduce((n, item) => n + item.num_pending, 0),
        ackPending: reply.consumers.reduce((n, item) => n + item.num_ack_pending, 0) };
    }));
    const [[outbox]] = await postgres.query("SELECT count(*) FROM outbox_events WHERE status='pending' AND event_type='notification.message_fanout'");
    const snapshot = { measuredAt: new Date().toISOString(), queues, outbox: Number(outbox) };
    if (!snapshot.outbox && queues.every(queue => queue.pending === 0 && queue.ackPending === 0)) return snapshot;
    if (attempt < 20) await delay(500);
  }
  throw new Error('fixture queues did not drain between diagnostic samples');
}

async function runCase(name, separateSender) {
  const reportPath = path.join(output, `${name}.json`);
  const log = await open(path.join(output, `${name}.log`), 'wx');
  try {
    const env = { ...process.env, SYNCWAVE_CAPACITY_MODE: 'bursts', SYNCWAVE_CAPACITY_WITH_AGENT: '0',
      SYNCWAVE_CAPACITY_NOT_OFFLINE_PUSH: '0', SYNCWAVE_CAPACITY_TRACE_ENDPOINTS: '1',
      SYNCWAVE_CAPACITY_SEPARATE_SENDER: separateSender ? '1' : '0', SYNCWAVE_CAPACITY_REPORT: reportPath };
    for (const key of ['SYNCWAVE_TEST_AGENT_OPENAI_KEY', 'OPENAI_API_KEY', 'OPENAI_API_KEY_2', 'SYNCWAVE_CAPACITY_NATS_PASSWORD']) delete env[key];
    const child = spawn(process.execPath, [load], { env, windowsHide: true, stdio: ['ignore', log.fd, log.fd] });
    const [exitCode] = await once(child, 'close');
    const report = JSON.parse(await readFile(reportPath, 'utf8'));
    return { exitCode, ready: report.ready, room: report.diagnosticRoom, orderErrors: report.orderErrors.length,
      error: report.error ?? null, phases: measurePhases(report) };
  } finally {
    await log.close();
  }
}

await mkdir(output, { recursive: true });
const postgres = connectPostgresObserver();
const report = { rates, room: process.env.SYNCWAVE_CAPACITY_DIAGNOSTIC_ROOM, cases: [] };
try {
  for (const [name, separateSender] of [['a1-inline', false], ['b1-worker', true], ['b2-worker', true], ['a2-inline', false]]) {
    const before = await observeIdle(postgres);
    const result = await runCase(name, separateSender);
    report.cases.push({ name, separateSender, before, ...result });
    assert.ok(!result.error && result.ready?.total === 500 && result.ready?.onA === 250 && !result.orderErrors);
    assert.equal(result.phases.length, rates.split(',').length);
    for (const phase of result.phases) {
      assert.equal(phase.persisted, 1000);
      assert.equal(phase.recipientsObserved, 500000);
      assert.equal(phase.timingSamples, 1000);
    }
  }
  report.after = await observeIdle(postgres);
  report.pairedRateGaps = rates.split(',').map((rate, index) => {
    const actual = report.cases.map(item => item.phases[index].actualTransportSendsPerSecond);
    return { planned: Number(rate), actual, range: +(Math.max(...actual) - Math.min(...actual)).toFixed(2) };
  });
} finally {
  postgres.close();
  await writeFile(path.join(output, 'pair-summary.json'), JSON.stringify(report, null, 2) + '\n', { flag: 'wx' });
}
