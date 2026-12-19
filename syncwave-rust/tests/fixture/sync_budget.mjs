// S5 real sync/after_change/recall budget. Every request hits Identity,
// Collaboration and (for sync) the Realtime BFF/real PG. No mocks.
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { makeFriends } from './g2_friend.mjs';

const identityBase = process.env.SYNCWAVE_SYNC_IDENTITY_ENDPOINT ?? 'http://127.0.0.1:17001';
const collaborationBase =
  process.env.SYNCWAVE_SYNC_COLLABORATION_ENDPOINT ?? 'http://127.0.0.1:17002';
const gatewayBase = process.env.SYNCWAVE_SYNC_GATEWAY ?? 'http://127.0.0.1:17003';
const password = 'correct horse battery';
const unique = prefix => `${prefix}${crypto.randomBytes(8).toString('hex')}`;
const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../..');

function assert(condition, message) {
  if (!condition) throw new Error(message);
}

function readEnv(name) {
  const env = fs.readFileSync(path.join(repoRoot, 'syncwave-rust', name), 'utf8');
  return Object.fromEntries(
    env
      .split(/\r?\n/)
      .filter(line => line.includes('='))
      .map(line => {
        const index = line.indexOf('=');
        return [line.slice(0, index), line.slice(index + 1)];
      }),
  );
}

async function request(base, method, pathName, token, body, headers = {}) {
  const started = performance.now();
  const requestHeaders = { Accept: 'application/json', ...headers };
  if (body !== undefined) requestHeaders['Content-Type'] = 'application/json';
  if (token) requestHeaders.Authorization = `Bearer ${token}`;
  const response = await fetch(`${base}${pathName}`, {
    method,
    headers: requestHeaders,
    body: body === undefined ? undefined : JSON.stringify(body),
    signal: AbortSignal.timeout(15_000),
  });
  const text = await response.text();
  const latency = performance.now() - started;
  let json = null;
  if (text) {
    try {
      json = JSON.parse(text);
    } catch {
      json = null;
    }
  }
  return { status: response.status, json, text, latency, bytes: Buffer.byteLength(text) };
}

async function user(prefix) {
  const username = unique(prefix);
  const registered = await request(identityBase, 'POST', '/v1/auth/register', null, {
    username,
    password,
  });
  assert(registered.status === 201, `register failed ${registered.status}`);
  const loggedIn = await request(identityBase, 'POST', '/v1/auth/login', null, {
    username,
    password,
    device: { name: 'S5 budget', platform: 'test' },
  });
  assert(loggedIn.status === 200, `login failed ${loggedIn.status}`);
  return { id: loggedIn.json.user.id, token: loggedIn.json.access_token };
}

async function send(owner, roomId, index) {
  return request(collaborationBase, 'POST', `/v1/rooms/${roomId}/messages`, owner.token, {
    client_msg_id: `budget-${index}-${crypto.randomBytes(4).toString('hex')}`,
    content_type: 'text/plain',
    content: `budget message ${index}`,
  });
}

function percentile(values, percent) {
  if (values.length === 0) return null;
  const sorted = [...values].sort((a, b) => a - b);
  const index = Math.min(sorted.length - 1, Math.ceil((percent / 100) * sorted.length) - 1);
  return sorted[Math.max(0, index)];
}

function summarize(name, samples) {
  const success = samples.filter(sample => sample.ok);
  const latencies = success.map(sample => sample.latency);
  const bytes = success.map(sample => sample.bytes);
  return {
    scenario: name,
    samples: samples.length,
    success: success.length,
    errors: samples.length - success.length,
    p50_ms: percentile(latencies, 50),
    p95_ms: percentile(latencies, 95),
    p99_ms: percentile(latencies, 99),
    avg_response_bytes: bytes.length
      ? Math.round(bytes.reduce((total, value) => total + value, 0) / bytes.length)
      : null,
    max_response_bytes: bytes.length ? Math.max(...bytes) : null,
  };
}

async function pool(total, concurrency, work) {
  const results = new Array(total);
  let next = 0;
  await Promise.all(
    Array.from({ length: concurrency }, async () => {
      while (next < total) {
        const index = next;
        next += 1;
        results[index] = await work(index);
      }
    }),
  );
  return results;
}

const owner = await user('budo');
const member = await user('budm');
await makeFriends(collaborationBase, owner, member);
const created = await request(collaborationBase, 'POST', '/v1/rooms', owner.token, {
  type: 'group',
  name: `S5 budget ${Date.now()}`,
  member_ids: [member.id],
});
assert(created.status === 201, `create room failed ${created.status}`);
const roomId = created.json.id;
const baselineHistory = await request(
  collaborationBase,
  'GET',
  `/v1/rooms/${roomId}/messages?limit=1`,
  owner.token,
);
assert(baselineHistory.status === 200, `baseline history failed ${baselineHistory.status}`);
const afterChangeBaseline = baselineHistory.json.change_token;
const firstMessage = await send(owner, roomId, 'after-change-anchor');
assert(firstMessage.status === 200, `anchor send failed ${firstMessage.status}`);

const syncSamples = {};
for (const concurrency of [1, 5, 10]) {
  const results = await pool(100, concurrency, async () => {
    const response = await request(gatewayBase, 'GET', '/v1/sync?limit=50', owner.token);
    return { ...response, ok: response.status === 200 };
  });
  syncSamples[concurrency] = summarize(`sync@${concurrency}`, results);
}

const afterChangeSamples = {};
for (const concurrency of [1, 5, 10]) {
  const results = await pool(100, concurrency, async () => {
    const response = await request(
      collaborationBase,
      'GET',
      `/v1/rooms/${roomId}/messages?after_change=${encodeURIComponent(afterChangeBaseline)}&limit=50`,
      owner.token,
    );
    return { ...response, ok: response.status === 200 };
  });
  afterChangeSamples[concurrency] = summarize(`after_change@${concurrency}`, results);
}

const localEnv = readEnv('collaboration.local.env');
const identityContext = await request(
  'http://127.0.0.1:17001',
  'POST',
  '/internal/v1/auth/sessions/verify',
  localEnv.SYNCWAVE_IDENTITY_SERVICE_TOKEN,
  { access_token: owner.token },
);
assert(identityContext.status === 200, `identity internal verify failed ${identityContext.status}`);
const internalHeaders = {
  'X-Syncwave-User-Id': identityContext.json.user_id,
  'X-Syncwave-Device-Id': identityContext.json.device_id,
  'X-Syncwave-Session-Id': identityContext.json.session_id,
};
const internalSamples = await pool(20, 5, async () => {
  const response = await request(
    'http://127.0.0.1:17002',
    'GET',
    '/internal/v1/sync?limit=50',
    localEnv.SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN,
    undefined,
    internalHeaders,
  );
  return { ...response, ok: response.status === 200 };
});
const internal = summarize('internal_sync@5', internalSamples);

const recallMessages = [];
for (let index = 0; index < 60; index += 1) {
  const response = await send(owner, roomId, `recall-${index}`);
  assert(response.status === 200, `recall setup send ${index} failed ${response.status}`);
  recallMessages.push(response.json.message_id);
}
const recallSamples = {};
let cursor = 0;
for (const concurrency of [1, 5, 10]) {
  const batch = recallMessages.slice(cursor, cursor + 20);
  cursor += 20;
  const results = await pool(batch.length, concurrency, async index => {
    const response = await request(
      collaborationBase,
      'POST',
      `/v1/rooms/${roomId}/messages/${batch[index]}/recall`,
      owner.token,
    );
    return { ...response, ok: response.status === 200 };
  });
  recallSamples[concurrency] = summarize(`recall@${concurrency}`, results);
}

const all = [
  ...Object.values(syncSamples),
  ...Object.values(afterChangeSamples),
  internal,
  ...Object.values(recallSamples),
];
assert(all.every(entry => entry.errors === 0), 'clean budget must not have request errors');

console.log(
  JSON.stringify(
    {
      room_id: roomId,
      sync: syncSamples,
      after_change: afterChangeSamples,
      internal_sync: internal,
      recall: recallSamples,
      total_requests: all.reduce((total, entry) => total + entry.samples, 0),
      total_errors: all.reduce((total, entry) => total + entry.errors, 0),
    },
    null,
    2,
  ),
);
