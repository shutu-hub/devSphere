import assert from 'node:assert/strict';
import { once } from 'node:events';
import { readFile, statfs } from 'node:fs/promises';
import net from 'node:net';
import { setTimeout as delay } from 'node:timers/promises';
import WebSocket from 'ws';
import { api, bearer, loginApi, services } from './chat-helpers.mjs';
import { compareCompactLeases } from './chat-redis-compact-lease-probe.mjs';

const fixture = process.env.SYNCWAVE_CAPACITY_FIXTURE;
const password = process.env.SYNCWAVE_TEST_REDIS_PUSH_PASSWORD;
const expected = 500;
const rounds = 64;
assert.ok(fixture && password, 'configure the existing Windows isolation fixture and read credential');
assert.equal(services.identity, 'http://127.0.0.1:38101');
assert.equal(services.realtime, 'http://127.0.0.1:38103');
assert.equal(services.realtimeB, 'http://127.0.0.1:38104');

async function checkSpace() {
  const { bsize, bavail } = await statfs(fixture);
  assert.ok(bsize * bavail >= 512 * 1024 * 1024, 'insufficient host space for more fixture sessions');
}

function request(parts) {
  const encoded = parts.map(part => `$${Buffer.byteLength(part)}\r\n${part}\r\n`);
  return Buffer.from(`*${parts.length}\r\n${encoded.join('')}`);
}

function parseReply(buffer, offset) {
  const end = buffer.indexOf('\r\n', offset);
  if (end < 0) return null;
  const header = buffer.toString('ascii', offset + 1, end);
  let next = end + 2;
  switch (buffer[offset]) {
    case 43: return { next, value: header };
    case 45: throw new Error('Redis rejected the fixture command');
    case 36: {
      const size = Number(header);
      if (size === -1) return { next, value: null };
      assert.ok(Number.isSafeInteger(size) && size >= 0, 'unexpected Redis bulk size');
      if (next + size + 2 > buffer.length) return null;
      return { next: next + size + 2, value: buffer.toString('utf8', next, next + size) };
    }
    case 42: {
      const size = Number(header);
      assert.ok(Number.isSafeInteger(size) && size >= 0 && size <= 1024, 'unexpected Redis array size');
      const value = [];
      for (let index = 0; index < size; index += 1) {
        const entry = parseReply(buffer, next);
        if (!entry) return null;
        value.push(entry.value);
        next = entry.next;
      }
      return { next, value };
    }
    default: throw new Error('unexpected Redis frame type');
  }
}

async function exchange(socket, data, count) {
  return new Promise((resolve, reject) => {
    const started = performance.now();
    let bytes = Buffer.alloc(0);
    const timeout = setTimeout(() => finish(new Error('Redis diagnostic request timed out')), 4000);
    function finish(error, result) {
      clearTimeout(timeout);
      socket.off('data', collect);
      socket.off('error', failed);
      socket.off('close', failed);
      if (error) reject(error);
      else resolve(result);
    }
    function failed() { finish(new Error('Redis disconnected during the diagnostic')); }
    function collect(chunk) {
      bytes = Buffer.concat([bytes, chunk]);
      try {
        assert.ok(bytes.length <= 2 * 1024 * 1024, 'unbounded reply in the diagnostic');
        const values = [];
        let next = 0;
        for (let index = 0; index < count; index += 1) {
          const reply = parseReply(bytes, next);
          if (!reply) return;
          values.push(reply.value);
          next = reply.next;
        }
        assert.equal(next, bytes.length);
        finish(null, { values, milliseconds: performance.now() - started, rxBytes: bytes.length, txBytes: data.length });
      } catch (error) { finish(error); }
    }
    socket.on('data', collect);
    socket.on('error', failed);
    socket.on('close', failed);
    socket.write(data, error => { if (error) failed(); });
  });
}

const clients = new Set();
let transientHandshakes = 0;
async function connect(actor, gateway) {
  for (let attempt = 0; attempt < 3; attempt += 1) {
    try { return await connectOnce(actor, gateway); }
    catch (error) {
      if (error.message !== 'Unexpected server response: 503' || attempt === 2) throw error;
      transientHandshakes += 1;
      await delay(250);
    }
  }
}

async function connectOnce(actor, gateway) {
  const { ticket } = await api('identity', '/v1/auth/ws-ticket', { method: 'POST', headers: bearer(actor.access_token) });
  const url = new URL('/ws', gateway);
  url.protocol = 'ws:';
  url.searchParams.set('ticket', ticket);
  const socket = new WebSocket(url, ['syncwave.ws.v5'], { handshakeTimeout: 10000 });
  clients.add(socket);
  socket.on('error', () => {});
  let body;
  try { [body] = await once(socket, 'message', { signal: AbortSignal.timeout(14000) }); }
  catch (error) { socket.terminate(); throw error; }
  const ready = JSON.parse(body.toString());
  assert.equal(ready.type, 'connection.ready');
  assert.equal(ready.version, 5);
  assert.equal(ready.user_id, actor.user.id);
  assert.match(ready.connection_id, /^[1-9][0-9]{0,18}$/);
  return { actor, gateway, socket, connectionId: ready.connection_id };
}

async function measureLiveSnapshot(verify, decode, read, indices, leases) {
  const executable = process.env.SYNCWAVE_TEST_REDIS_PROBE_EXE;
  if (!executable) return false;
  const live = await read(false);
  verify(decode(live.raw));
  const measurements = await compareCompactLeases({ executable, indices, leases, live, request, exchange, summary });
  console.log(JSON.stringify({ endpoints: [services.realtime, services.realtimeB], online: expected,
    transientHandshakes, sample: 'real_gateway_lease_values', liveBytes: live.rxBytes,
    percentileOrder: ['p50', 'p95', 'p99'], measurements }));
  return true;
}

const indexKey = client => `syncwave:realtime:user:${client.actor.user.id}:leases`;
const leaseKey = client => `syncwave:realtime:lease:${client.connectionId}`;
function makeReader(socket, indices, leases) {
  const paired = Buffer.concat([request(['MGET', ...indices]), request(['MGET', ...leases])]);
  const combined = request(['MGET', ...indices, ...leases]);
  return async concat => {
    const response = await exchange(socket, concat ? combined : paired, concat ? 1 : 2);
    const raw = concat ? response.values[0] : response.values.flat();
    assert.equal(raw.length, indices.length + leases.length);
    return { ...response, raw };
  };
}

function sameValues(left, right) {
  return left.length === right.length && left.every((value, index) => value === right[index]);
}

function summary(samples, field) {
  const ordered = samples.map(sample => sample[field]).sort((a, b) => a - b);
  return [50, 95, 99].map(p => Number(ordered[Math.ceil(ordered.length * p / 100) - 1].toFixed(3)));
}

async function compareMgetVariants(verify, decode, read, users) {
  for (let warm = 0; warm < 4; warm += 1) { verify(decode((await read(warm % 2 === 0)).raw)); }
  const samples = { pipeline: [], combined: [] };
  for (let iteration = 0; iteration < rounds; iteration += 1) {
    let baseline;
    for (const concat of iteration % 2 === 0 ? [false, true] : [true, false]) {
      const response = await read(concat);
      const decoded = decode(response.raw);
      verify(decoded);
      if (baseline) assert.ok(sameValues(response.raw, baseline), 'paired read changed a fixture response');
      else baseline = response.raw;
      samples[concat ? 'combined' : 'pipeline'].push({
        milliseconds: response.milliseconds, decodeMs: decoded.milliseconds, txBytes: response.txBytes, rxBytes: response.rxBytes,
      });
    }
  }
  assert.ok(users.every(client => client.socket.readyState === WebSocket.OPEN));
  let online = true;
  const first = users[0];
  first.socket.close();
  await once(first.socket, 'close', { signal: AbortSignal.timeout(5000) });
  for (let attempt = 0; attempt < 30; attempt += 1) {
    const after = await read(true);
    if (after.raw[0] === null && after.raw[expected] === null) { online = false; break; }
    await delay(75);
  }
  assert.equal(online, false, 'closed connection is no longer indexed or leased');
  const reconnected = await connect(first.actor, first.gateway);
  assert.notEqual(reconnected.connectionId, first.connectionId);
  const after = await read(true);
  assert.ok(sameValues(after.raw, (await read(false)).raw), 'reconnect responses differed');
  const reconnectedIndex = JSON.parse(after.raw[0]);
  assert.ok(reconnectedIndex?.length === 1 && reconnectedIndex[0] === reconnected.connectionId);
  assert.equal(after.raw[expected], null, 'hinted old lease must never regain eligibility');
  console.log(JSON.stringify({ endpoints: [services.realtime, services.realtimeB], online: expected, rounds, transientHandshakes,
    reconnectInvalidatesHint: true, percentileOrder: ['p50', 'p95', 'p99'],
    measurements: Object.fromEntries(Object.entries(samples).map(([name, rows]) => [name,
      Object.fromEntries(['milliseconds', 'decodeMs', 'txBytes', 'rxBytes'].map(field => [field, summary(rows, field)]))])),
  }));
}

const credentials = JSON.parse(await readFile(fixture, 'utf8'));
assert.equal(credentials.identityEndpoint, services.identity);
assert.equal(new Set(credentials.usernames).size, expected);
const users = [];
let redis;
try {
  for (let offset = 0; offset < expected; offset += 10) {
    await checkSpace();
    const names = credentials.usernames.slice(offset, offset + 10);
    const results = await Promise.allSettled(names.map(async (name, position) => connect(await loginApi(name, credentials.password),
      (offset + position) % 2 === 0 ? services.realtime : services.realtimeB)));
    for (const result of results) {
      if (result.status === 'rejected') throw result.reason;
      users.push(result.value);
    }
  }
  assert.equal(users.length, expected);
  assert.equal(new Set(users.map(client => client.actor.user.id)).size, expected);
  redis = net.createConnection({ host: '127.0.0.1', port: 38379 });
  redis.on('error', () => {});
  await once(redis, 'connect', { signal: AbortSignal.timeout(4000) });
  const auth = await exchange(redis, request(['AUTH', 'realtime-push', password]), 1);
  assert.equal(auth.values[0], 'OK');
  const indices = users.map(indexKey);
  const leases = users.map(leaseKey);
  const read = makeReader(redis, indices, leases);
  function decode(raw) {
    const started = performance.now();
    const members = raw.slice(0, expected).map(value => JSON.parse(value));
    const records = raw.slice(expected).map(value => JSON.parse(value));
    return { members, records, milliseconds: performance.now() - started };
  }
  function verify({ members, records }) {
    users.forEach((client, index) => {
      assert.ok(members[index]?.length === 1 && members[index][0] === client.connectionId, 'fixture user index drifted');
      assert.ok(records[index]?.connection_id === client.connectionId
        && records[index]?.user_id === client.actor.user.id, 'fixture lease identity drifted');
    });
  }
  if (!(await measureLiveSnapshot(verify, decode, read, indices, leases))) {
    await compareMgetVariants(verify, decode, read, users);
  }
} finally {
  redis?.destroy();
  for (const socket of clients) socket.terminate();
}
