import assert from 'node:assert/strict';
import { execFile, spawn } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import { once } from 'node:events';
import { open } from 'node:fs/promises';
import path from 'node:path';
import test from 'node:test';
import { setTimeout as delay } from 'node:timers/promises';
import { promisify } from 'node:util';
import { api, bearer, createGroup, loginApi, makeFriends, registerApi, services,
  uniqueSuffix, waitForPersisted } from './chat-helpers.mjs';
import { connectPostgresObserver } from './chat-capacity-observer.mjs';
import { requestFixtureJetStream } from './chat-native-jetstream.mjs';
import { openGatewaySocket } from './chat-wire-fixture.mjs';
import { parseServerFrame } from '../src/shared/realtime/protocol.ts';

const origin = 'http://127.0.0.1:39296';
const packedCandidate = process.env.SYNCWAVE_TEST_EPHEMERAL_PACKED_CANDIDATE === '1';
const shards = 32;
const roles = {
  seq: { stream: 'SYNCWAVE_MESSAGE_TO_REDIS', subject: 'events.message.to_redis', maxAckPending: 1 },
  push: { stream: 'SYNCWAVE_MESSAGE_TO_PUSH', subject: 'events.message.to_push', maxAckPending: 1 },
  persist: { stream: 'SYNCWAVE_MESSAGE_TO_PERSIST', subject: 'events.message.to_persist', maxAckPending: 8 },
};
const windows = [1, 5, 10, 1, 5, 10, 1, 5, 10, 5];
const exec = promisify(execFile);

function shardForRoom(roomId) {
  let hash = 14695981039346656037n;
  for (const byte of Buffer.from(roomId)) hash = BigInt.asUintN(64, (hash ^ BigInt(byte)) * 1099511628211n);
  return Number(hash % BigInt(shards));
}

async function waitFor(check, label, timeout = 20000) {
  const deadline = Date.now() + timeout;
  do {
    if (await check()) return;
    await delay(100);
  } while (Date.now() < deadline);
  assert.fail(label);
}

function fixtureConfig(role) {
  return JSON.parse(process.env[`SYNCWAVE_TEST_EPHEMERAL_${role.toUpperCase()}_ENV`] ?? '{}');
}

async function ownerReleased(role, shard) {
  const redisCli = process.env.SYNCWAVE_TEST_EPHEMERAL_REDIS_CLI;
  assert.ok(redisCli && path.isAbsolute(redisCli));
  const redis = new URL(fixtureConfig(role).SYNCWAVE_MESSAGE_REDIS_URL);
  assert.equal(redis.protocol, 'redis:');
  assert.equal(redis.host, packedCandidate && role === 'push' ? '127.0.0.1:39879' : '127.0.0.1:38379');
  const env = { PATH: process.env.PATH, SystemRoot: process.env.SystemRoot, REDISCLI_AUTH: decodeURIComponent(redis.password) };
  const { stdout } = await exec(redisCli,
    ['-h', redis.hostname, '-p', redis.port, '--user', decodeURIComponent(redis.username), '--raw',
      'GET', `syncwave:message:owner:${role}:${shard}`],
    { windowsHide: true, timeout: 2000, env });
  assert.ok(!/^(?:ERR|NOPERM|NOAUTH|WRONGPASS)\b/.test(stdout), `Redis rejected the ${role} owner probe`);
  return stdout.trim() === '';
}

async function spawnFixture(role, label, extra) {
  const prefix = `SYNCWAVE_TEST_EPHEMERAL_${role.toUpperCase()}`;
  const exe = process.env[`${prefix}_EXE`];
  const logDirectory = process.env.SYNCWAVE_TEST_EPHEMERAL_LOG_DIR;
  assert.ok(exe && path.isAbsolute(exe));
  assert.ok(logDirectory && path.isAbsolute(logDirectory));
  const config = fixtureConfig(role);
  assert.equal(config.SYNCWAVE_NATS_URL, 'nats://127.0.0.1:38222');
  const base = Object.fromEntries(Object.entries(process.env).filter(([name]) =>
    !name.startsWith('SYNCWAVE_') && !name.startsWith('OPENAI_API_KEY') && name !== 'PGPASSWORD'));
  const log = await open(path.join(logDirectory, `${role}-${label}.log`), 'wx');
  const child = spawn(exe, [], { windowsHide: true, env: { ...base, ...config, ...extra },
    stdio: ['ignore', log.fd, log.fd] });
  const ended = once(child, 'exit').finally(() => log.close());
  void ended.catch(() => {});
  return {
    pid: child.pid,
    get running() { return Boolean(child.pid && child.exitCode === null && child.signalCode === null); },
    assertRunning() {
      assert.ok(this.running, `${role} ${label} exited before readiness`);
    },
    async stop() {
      if (child.pid && child.exitCode === null && child.signalCode === null) child.kill();
      await ended;
    },
  };
}

async function observeRoom(sockets, endpoint, token, roomId) {
  const socket = await openGatewaySocket(endpoint, token);
  sockets.push(socket);
  const byKey = new Map();
  socket.addEventListener('message', event => {
    const frame = typeof event.data === 'string' ? parseServerFrame(event.data) : null;
    if (!['message.ephemeral', 'message.created'].includes(frame?.type) || frame.data.room_id !== roomId) return;
    const key = frame.data.client_msg_id;
    const records = byKey.get(key) ?? [];
    records.push(frame);
    byKey.set(key, records);
  });
  return byKey;
}

test('real Seq and Push restart recover online-only messages without writing history', { timeout: 420000 }, async t => {
  assert.equal(process.platform, 'win32');
  assert.deepEqual(services, {
    identity: 'http://127.0.0.1:38101', collaboration: 'http://127.0.0.1:38102',
    realtime: packedCandidate ? 'http://127.0.0.1:39297' : 'http://127.0.0.1:38103',
    realtimeB: packedCandidate ? 'http://127.0.0.1:39298' : 'http://127.0.0.1:38104',
    files: 'http://127.0.0.1:38105',
  });
  const password = process.env.SYNCWAVE_TEST_EPHEMERAL_NATS_SETUP_PASSWORD;
  assert.ok(password);
  const broker = (method, stream, name, body) =>
    requestFixtureJetStream(38222, password, `$JS.API.CONSUMER.${method}.${stream}.${name}`, body);
  const postgres = connectPostgresObserver();
  t.after(() => postgres.close());
  const userPassword = 'Ephemeral restart synthetic fixture';
  const suffix = uniqueSuffix();
  const senderName = `ephr_sender_${suffix}`;
  const recipientName = `ephr_peer_${suffix}`;
  await Promise.all([registerApi(senderName, userPassword), registerApi(recipientName, userPassword)]);
  const [sender, recipientA, recipientB] = await Promise.all([
    loginApi(senderName, userPassword), loginApi(recipientName, userPassword), loginApi(recipientName, userPassword),
  ]);
  await makeFriends(sender.access_token, recipientA.access_token, recipientA.user.id);
  let room;
  let shard;
  for (let attempt = 0; attempt < 40; attempt += 1) {
    const candidate = await createGroup(sender.access_token, `Ephemeral ${suffix} ${attempt}`, [recipientA.user.id]);
    const candidateShard = shardForRoom(candidate.id);
    if (candidateShard < 16) continue;
    const candidates = await Promise.all(Object.entries(roles).map(([role, stage]) =>
      broker('INFO', stage.stream, `message-${role}-${candidateShard}`)));
    if (!candidates.every(state => state.error?.code === 404)) continue;
    room = candidate;
    shard = candidateShard;
    break;
  }
  assert.ok(room, 'an isolated worker shard above the running 0–15 range is required');
  assert.match(room.id, /^[1-9][0-9]{0,18}$/);
  const consumer = (role, method = 'INFO', body) => broker(method, roles[role].stream, `message-${role}-${shard}`, body);
  const owned = [];
  const workers = new Map();
  const sockets = [];
  let collaboration;
  const shardConfig = { SYNCWAVE_MESSAGE_SHARDS: String(shards), SYNCWAVE_MESSAGE_SHARD_START: String(shard),
    SYNCWAVE_MESSAGE_SHARD_END: String(shard + 1), SYNCWAVE_MESSAGE_OWNER_TTL_MS: '3000',
    SYNCWAVE_MESSAGE_OWNER_HEARTBEAT_MS: '500' };
  t.after(async () => {
    try {
      if (workers.size === 3 && !(await queuesDrained())) {
        for (const [role, worker] of workers) if (!worker.running) await startWorker(role, 'cleanup');
        await waitFor(queuesDrained, 'preserve isolated queues when accepted work cannot be reconciled');
      }
    } finally {
      for (const socket of sockets) socket.close();
      const stops = [...workers.values()].map(worker => worker.stop());
      if (collaboration) stops.push(collaboration.stop());
      await Promise.allSettled(stops);
    }
    for (const role of owned) {
      const state = await consumer(role);
      assert.equal(state.num_pending + state.num_ack_pending, 0, `preserve queued evidence on ${role}/${shard}`);
      assert.equal((await consumer(role, 'DELETE')).success, true);
    }
  });
  console.log(JSON.stringify({ packedCandidate, shard, roomId: room.id, stage: 'isolated fixture' }));
  for (const role of Object.keys(roles)) assert.equal((await consumer(role)).error?.code, 404);
  for (const [role, stage] of Object.entries(roles)) {
    const name = `message-${role}-${shard}`;
    const created = await consumer(role, 'DURABLE.CREATE', { stream_name: stage.stream, config: {
      durable_name: name, deliver_policy: 'all', ack_policy: 'explicit', ack_wait: 30000000000,
      filter_subject: `${stage.subject}.${shard}`, max_deliver: -1, max_ack_pending: stage.maxAckPending,
    } });
    assert.equal(created.name, name, `create the isolated ${role} consumer`);
    owned.push(role);
  }
  async function queuesDrained() {
    const states = await Promise.all(Object.keys(roles).map(role => consumer(role)));
    return states.every(state => state.num_pending === 0 && state.num_ack_pending === 0);
  }
  async function startWorker(role, epoch) {
    await waitFor(() => ownerReleased(role, shard), `Redis still holds the previous ${role} lease for ${shard}`);
    const config = packedCandidate && role === 'persist' ? { ...shardConfig, SYNCWAVE_SNOWFLAKE_INSTANCE_ID: '7628' } : shardConfig;
    const worker = await spawnFixture(role, epoch, config);
    workers.set(role, worker);
    await waitFor(async () => {
      worker.assertRunning();
      const status = await consumer(role);
      return status.num_waiting > 0;
    }, `${role} did not obtain the isolated shard after epoch ${epoch}`);
    return worker;
  }
  collaboration = await spawnFixture('collaboration', 'initial', {
    SYNCWAVE_BIND: new URL(origin).host, SYNCWAVE_MESSAGE_SHARDS: String(shards), SYNCWAVE_SNOWFLAKE_INSTANCE_ID: '7623',
  });
  await waitFor(async () => {
    collaboration.assertRunning();
    return (await fetch(`${origin}/health/ready`, { signal: AbortSignal.timeout(1000) }).catch(() => null))?.ok;
  }, 'dedicated Collaboration did not become ready');
  for (const role of Object.keys(roles)) await startWorker(role, 0);
  const endpoints = await Promise.all([
    observeRoom(sockets, services.realtime, recipientA.access_token, room.id),
    observeRoom(sockets, services.realtimeB, recipientB.access_token, room.id),
  ]);
  let sends = 0;
  async function send(body) {
    const response = await fetch(`${origin}/v1/rooms/${room.id}/messages`, {
      method: 'POST', headers: bearer(sender.access_token), body: JSON.stringify(body), signal: AbortSignal.timeout(6000),
    });
    assert.equal(response.status, 200);
    const ack = await response.json();
    assert.equal(ack.client_msg_id, body.client_msg_id);
    sends += 1;
    return ack.message_id;
  }
  const ephemeral = new Map();
  const durable = [];
  for (const role of ['seq', 'push']) {
    for (const [index, concurrency] of windows.entries()) {
      const persistBefore = (await consumer('persist')).delivered.consumer_seq;
      const previous = workers.get(role);
      previous.assertRunning();
      await previous.stop();
      await waitFor(async () => {
        const state = await consumer(role);
        return state.num_waiting === 0 && state.num_ack_pending === 0 && state.num_pending === 0;
      }, `${role} retained a pull or unconfirmed marker after its process exited`);
      const requests = Array.from({ length: concurrency }, (_, item) => {
        const typing = (index + item) % 2 === 0;
        return { client_msg_id: randomBytes(16).toString('hex'), content_type: typing ? 'typing' : 'text/plain',
          content: typing ? '{}' : `online-only ${role} ${index} ${item}`, ...(typing ? {} : { metadata: { is_online_only: true } }) };
      });
      const ids = await Promise.all(requests.map(send));
      await waitFor(async () => (await consumer(role)).num_pending === concurrency,
        `${role} did not hold the accepted ephemeral work while stopped`);
      for (const endpoint of endpoints) for (const request of requests) assert.ok(!endpoint.has(request.client_msg_id));
      const replacement = await startWorker(role, index + 1);
      assert.notEqual(replacement.pid, previous.pid);
      await waitFor(() => endpoints.every(endpoint => requests.every(request => endpoint.has(request.client_msg_id))),
        `both Gateways did not deliver ${role} round ${index + 1}`);
      assert.equal((await consumer('persist')).delivered.consumer_seq, persistBefore);
      requests.forEach((request, item) => ephemeral.set(request.client_msg_id, ids[item]));

      const marker = randomBytes(16).toString('hex');
      const markerId = await send({ client_msg_id: marker, content_type: 'text/plain', content: `marker ${role} ${index}`,
        metadata: { not_offline_push: true } });
      const terminal = await waitForPersisted(sender.access_token, room.id, marker);
      assert.equal(terminal.message_id, markerId);
      assert.equal(terminal.room_seq, durable.length + 1);
      await waitFor(() => endpoints.every(endpoint => endpoint.has(marker)), 'both Gateways must reach the durable boundary');
      durable.push(markerId);
      console.log(JSON.stringify({ role, round: index + 1, concurrency, stoppedPid: previous.pid,
        replacementPid: replacement.pid, onlineDeliveries: concurrency * endpoints.length, durableSequence: terminal.room_seq }));
    }
  }
  for (const endpoint of endpoints) {
    for (const [key, id] of ephemeral) {
      assert.equal(endpoint.get(key).length, 1);
      assert.equal(endpoint.get(key)[0].type, 'message.ephemeral');
      assert.equal(endpoint.get(key)[0].data.message_id, id);
      assert.ok(!Object.hasOwn(endpoint.get(key)[0].data, 'room_seq'));
    }
  }
  const persisted = await postgres.query(`SELECT id FROM messages WHERE room_id = ${room.id} ORDER BY room_seq`);
  assert.deepEqual(persisted.flat(), durable);
  const history = await api('collaboration', `/v1/rooms/${room.id}/messages?after_seq=0&limit=50`, {
    headers: bearer(recipientA.access_token), signal: AbortSignal.timeout(5000),
  });
  assert.deepEqual(history.items.map(item => item.id), durable);
  await waitFor(queuesDrained, 'owned queues did not drain');
  assert.equal(sends, ephemeral.size + durable.length);
  assert.ok(sends >= 100);
  console.log(JSON.stringify({ shard, seqRestarts: windows.length, pushRestarts: windows.length, sends,
    ephemeral: ephemeral.size, endpointDeliveries: ephemeral.size * endpoints.length, persisted: persisted.length, duplicates: 0 }));
});
