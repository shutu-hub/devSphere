import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import { once } from 'node:events';
import { open } from 'node:fs/promises';
import net from 'node:net';
import path from 'node:path';
import test from 'node:test';
import { setTimeout as delay } from 'node:timers/promises';
import { bearer, createDirect, createGroup, listMessages, loginApi, makeFriends, registerApi,
  services, uniqueSuffix, waitForPersisted } from './chat-helpers.mjs';
import { openGatewaySocket } from './chat-wire-fixture.mjs';
import { parseServerFrame } from '../src/shared/realtime/protocol.ts';

const brokerPort = 38222;
const testPort = 39293;
const faultServiceOrigin = `http://127.0.0.1:${testPort}`;
const packedCandidate = process.env.SYNCWAVE_TEST_PUBACK_PACKED_CANDIDATE === '1';
const seqStream = 'SYNCWAVE_MESSAGE_TO_REDIS';
const payloadCommands = new Set(['PUB', 'HPUB', 'MSG', 'HMSG']);
const maxFrameBytes = 2 * 1024 * 1024;

function forwardFrames(source, destination, intercept, failed) {
  let buffer = Buffer.alloc(0);
  source.on('data', chunk => {
    try {
      buffer = Buffer.concat([buffer, chunk]);
      while (buffer.length > 0) {
        const end = buffer.indexOf('\r\n');
        if (end < 0) break;
        const fields = buffer.subarray(0, end).toString('ascii').split(' ');
        const operation = fields[0];
        const payloadStart = end + 2;
        let frameEnd = payloadStart;
        let payload;
        if (payloadCommands.has(operation)) {
          const bytes = Number(fields.at(-1));
          const headers = operation.startsWith('H') ? Number(fields.at(-2)) : 0;
          assert.ok(Number.isSafeInteger(bytes) && bytes >= 0 && bytes <= maxFrameBytes);
          assert.ok(Number.isSafeInteger(headers) && headers >= 0 && headers <= bytes);
          frameEnd += bytes + 2;
          if (buffer.length < frameEnd) break;
          assert.equal(buffer.subarray(frameEnd - 2, frameEnd).toString('ascii'), '\r\n');
          payload = buffer.subarray(payloadStart + headers, payloadStart + bytes);
        }
        if (!intercept(fields, payload)) destination.write(buffer.subarray(0, frameEnd));
        buffer = buffer.subarray(frameEnd);
      }
      assert.ok(buffer.length <= maxFrameBytes, 'fixture proxy frame limit exceeded');
    } catch {
      failed();
      source.destroy();
      destination.destroy();
    }
  });
}

async function startFaultTransport() {
  const armed = new Set();
  const withheld = new Map();
  const sockets = new Set();
  let parseFailures = 0;
  const proxy = net.createServer(client => {
    const upstream = net.createConnection({ host: '127.0.0.1', port: brokerPort });
    const pending = new Map();
    for (const socket of [client, upstream]) {
      sockets.add(socket);
      socket.on('error', () => socket.destroy());
      socket.on('close', () => {
        sockets.delete(socket);
        (socket === client ? upstream : client).destroy();
      });
    }
    const fail = () => { parseFailures += 1; };
    forwardFrames(client, upstream, ([command, subject, inbox], payload) => {
      if (command !== 'HPUB' || !/^events\.message\.to_redis\.\d+$/.test(subject) ||
          !inbox?.startsWith('_INBOX.')) return false;
      const envelope = JSON.parse(payload);
      const key = envelope.data?.client_msg_id;
      if (armed.delete(key)) pending.set(inbox, { key, messageId: envelope.data.message_id });
      return false;
    }, fail);
    forwardFrames(upstream, client, ([command, subject], payload) => {
      if (!['MSG', 'HMSG'].includes(command) || !pending.has(subject)) return false;
      const result = JSON.parse(payload);
      if (result.stream !== seqStream || !Number.isSafeInteger(result.seq) || result.seq < 1 ||
          result.duplicate || result.error) return false;
      const { key, messageId } = pending.get(subject);
      pending.delete(subject);
      withheld.set(key, { messageId, brokerSequence: result.seq });
      return true;
    }, fail);
  });
  proxy.listen(0, '127.0.0.1');
  await once(proxy, 'listening');
  return {
    port: proxy.address().port, armed, withheld,
    failures: () => parseFailures,
    async close() {
      for (const socket of sockets) socket.destroy();
      await new Promise(resolve => proxy.close(resolve));
    },
  };
}

async function waitUntil(f, detail) {
  for (let attempt = 0; attempt < 100; attempt += 1) {
    if (await f()) return;
    await delay(100);
  }
  assert.fail(detail);
}

async function observeRoom(gateway, actor, roomId, t) {
  const ws = await openGatewaySocket(gateway, actor.access_token);
  t.after(() => ws.close());
  const events = new Map();
  ws.addEventListener('message', event => {
    const frame = typeof event.data === 'string' ? parseServerFrame(event.data) : null;
    if (frame?.type !== 'message.created' || frame.data.room_id !== roomId) return;
    const records = events.get(frame.data.client_msg_id) ?? [];
    records.push(frame.data);
    events.set(frame.data.client_msg_id, records);
  });
  return events;
}

test('lost broker PubAck recovers one persisted and visible message through the original client key', { timeout: 150000 }, async t => {
  const executable = process.env.SYNCWAVE_TEST_PUBACK_COLLAB_EXE;
  const logPath = process.env.SYNCWAVE_TEST_PUBACK_SERVER_LOG;
  assert.equal(process.platform, 'win32');
  assert.ok(executable && path.isAbsolute(executable));
  assert.ok(logPath && path.isAbsolute(logPath));
  assert.deepEqual(services, {
    identity: 'http://127.0.0.1:38101', collaboration: 'http://127.0.0.1:38102',
    realtime: packedCandidate ? 'http://127.0.0.1:39297' : 'http://127.0.0.1:38103',
    realtimeB: packedCandidate ? 'http://127.0.0.1:39298' : 'http://127.0.0.1:38104',
    files: 'http://127.0.0.1:38105',
  });
  const proxy = await startFaultTransport();
  t.after(() => proxy.close());
  const log = await open(logPath, 'wx');
  const child = spawn(executable, [], {
    env: { ...process.env, SYNCWAVE_BIND: `127.0.0.1:${testPort}`,
      ...(packedCandidate ? { SYNCWAVE_MESSAGE_SHARDS: '32', SYNCWAVE_SNOWFLAKE_INSTANCE_ID: '7626' } : {}),
      SYNCWAVE_NATS_URL: `nats://127.0.0.1:${proxy.port}` },
    windowsHide: true, stdio: ['ignore', log.fd, log.fd],
  });
  const childExit = once(child, 'exit');
  void childExit.catch(() => {});
  t.after(async () => {
    if (child.exitCode === null && child.signalCode === null) child.kill();
    await childExit;
    await log.close();
  });
  await waitUntil(async () => {
    if (child.exitCode !== null) assert.fail(`Fault fixture service exited with code ${child.exitCode}`);
    try {
      return (await fetch(`${faultServiceOrigin}/health/ready`, { signal: AbortSignal.timeout(1000) })).ok;
    } catch {
      return false;
    }
  }, 'Fault fixture Collaboration became ready');

  const suffix = uniqueSuffix();
  const password = 'PubAck transport synthetic fixture';
  const names = ['puback_sender_', 'puback_receiver_'].map(prefix => prefix + suffix);
  await Promise.all(names.map(name => registerApi(name, password)));
  const [sender, receiver] = await Promise.all(names.map(name => loginApi(name, password)));
  await makeFriends(sender.access_token, receiver.access_token, receiver.user.id);
  let room;
  if (packedCandidate) {
    for (let attempt = 0; attempt < 40; attempt += 1) {
      const candidate = await createGroup(sender.access_token, `PubAck ${suffix} ${attempt}`, [receiver.user.id]);
      let hash = 14695981039346656037n;
      for (const byte of Buffer.from(candidate.id)) hash = BigInt.asUintN(64, (hash ^ BigInt(byte)) * 1099511628211n);
      if (hash % 32n < 16n) continue;
      room = candidate;
      break;
    }
    assert.ok(room, 'PubAck fixture needs a room owned by the isolated candidate');
  } else {
    room = await createDirect(sender.access_token, receiver.user.id);
  }
  const [onA, onB] = await Promise.all([
    observeRoom(services.realtime, sender, room.id, t),
    observeRoom(services.realtimeB, receiver, room.id, t),
  ]);

  let sendHttpCalls = 0;
  async function send(body) {
    sendHttpCalls += 1;
    const response = await fetch(`${faultServiceOrigin}/v1/rooms/${room.id}/messages`, {
      method: 'POST', headers: bearer(sender.access_token), body: JSON.stringify(body),
      signal: AbortSignal.timeout(12000),
    });
    return { status: response.status, body: await response.json() };
  }
  const expected = new Map();
  const batches = [1, 5, 10, 10, 10, 5, 1];
  const faultCount = batches.reduce((total, size) => total + size, 0);
  for (const concurrency of batches) {
    const messages = Array.from({ length: concurrency }, (_, index) => ({
      client_msg_id: randomBytes(16).toString('hex'),
      content_type: 'text/plain',
      content: `PubAck synthetic ${expected.size + 1 + index}`,
    }));
    for (const { client_msg_id: key } of messages) proxy.armed.add(key);
    await Promise.all(messages.map(async message => {
      const key = message.client_msg_id;
      const lost = await send(message);
      assert.equal(lost.status, 503);
      assert.equal(lost.body.error.code, 'message_queue_unavailable');
      const broker = proxy.withheld.get(key);
      assert.ok(broker, 'a broker success acknowledgement must have been intercepted');
      const persisted = await waitForPersisted(sender.access_token, room.id, key);
      assert.equal(persisted.message_id, broker.messageId);
      const retry = await send(message);
      assert.equal(retry.status, 200);
      assert.equal(retry.body.message_id, broker.messageId);
      const conflict = await send({ ...message, content: 'different synthetic input' });
      assert.equal(conflict.status, 409);
      expected.set(key, { message, persisted, broker });
    }));
    console.log(JSON.stringify({ concurrency, withheld: proxy.withheld.size, recovered: expected.size }));
  }
  assert.equal(proxy.failures(), 0);
  assert.equal(proxy.armed.size, 0);
  assert.equal(proxy.withheld.size, faultCount);
  assert.equal(new Set([...proxy.withheld.values()].map(item => item.brokerSequence)).size, faultCount);
  const recoverySequence = faultCount + 1;
  const markerKey = randomBytes(16).toString('hex');
  const marker = await send({ client_msg_id: markerKey, content_type: 'text/plain', content: 'PubAck recovery boundary' });
  assert.equal(marker.status, 200);
  const markerStatus = await waitForPersisted(sender.access_token, room.id, markerKey);
  assert.equal(markerStatus.room_seq, recoverySequence);
  assert.equal(markerStatus.message_id, marker.body.message_id);
  await waitUntil(() => onA.has(markerKey) && onB.has(markerKey), 'Both real Gateways reached the recovery boundary');
  assert.equal(onA.size, recoverySequence);
  assert.equal(onB.size, recoverySequence);
  assert.deepEqual([...expected.values()].map(value => value.persisted.room_seq).sort((a, b) => a - b),
    Array.from({ length: faultCount }, (_, index) => index + 1));
  const history = await listMessages(receiver.access_token, room.id);
  assert.equal(history.items.length, recoverySequence);
  for (const [key, value] of expected) {
    const item = history.items.find(row => row.client_msg_id === key);
    assert.deepEqual([item.id, item.content, item.room_seq],
      [value.broker.messageId, value.message.content, value.persisted.room_seq]);
    for (const events of [onA, onB]) {
      assert.equal(events.get(key).length, 1);
      assert.equal(events.get(key)[0].message_id, value.broker.messageId);
    }
  }
  assert.equal(sendHttpCalls, faultCount * 3 + 1);
  assert.ok(sendHttpCalls >= 100);
  console.log(JSON.stringify({ injected: faultCount, persisted: expected.size, uniqueEndpointDeliveries: faultCount * 2,
    sendHttpCalls, persistedStatuses: recoverySequence, historyChecks: 1, duplicateDelivery: 0, recoveryBoundarySequence: markerStatus.room_seq }));
});
