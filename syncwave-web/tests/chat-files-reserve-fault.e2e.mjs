import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import { getEventListeners, once, setMaxListeners } from 'node:events';
import { open, readFile, writeFile } from 'node:fs/promises';
import http from 'node:http';
import path from 'node:path';
import test from 'node:test';
import { setTimeout as delay } from 'node:timers/promises';
import { api, bearer, createDirect, createGroup, loginApi, makeFriends, registerApi,
  services, uniqueSuffix, waitForPersisted } from './chat-helpers.mjs';
import { openGatewaySocket, waitForGatewayFrame } from './chat-wire-fixture.mjs';
import { parseServerFrame } from '../src/shared/realtime/protocol.ts';

const collaboration = 'http://127.0.0.1:39294';
const gateway = 'http://127.0.0.1:39295';
const packedCandidate = process.env.SYNCWAVE_TEST_RESERVE_PACKED_CANDIDATE === '1';

async function startFilesTransport(t) {
  const upstream = new URL(services.files);
  let unavailable = false;
  let interrupted = 0;
  const proxy = http.createServer((request, response) => {
    if (unavailable && request.method === 'POST' && request.url === '/internal/v1/files/references/reserve') {
      interrupted += 1;
      request.socket.destroy();
      return;
    }
    const forwarded = http.request({ hostname: upstream.hostname, port: upstream.port,
      method: request.method, path: request.url, headers: { ...request.headers, host: upstream.host },
    }, reply => {
      response.writeHead(reply.statusCode, reply.headers);
      reply.pipe(response);
    });
    response.on('close', () => forwarded.destroy());
    forwarded.on('error', () => response.destroy());
    request.pipe(forwarded);
  });
  proxy.listen(0, '127.0.0.1');
  await once(proxy, 'listening');
  t.after(() => new Promise(resolve => { proxy.close(resolve); proxy.closeAllConnections(); }));
  return {
    url: `http://127.0.0.1:${proxy.address().port}`,
    setUnavailable(value) { unavailable = value; },
    get interrupted() { return interrupted; },
  };
}

async function startFaultService(t, role, origin, overrides) {
  const prefix = `SYNCWAVE_TEST_RESERVE_${role}`;
  const executable = process.env[`${prefix}_EXE`];
  const directory = process.env.SYNCWAVE_TEST_RESERVE_LOG_DIR;
  assert.ok(executable && path.isAbsolute(executable));
  assert.ok(directory && path.isAbsolute(directory));
  const serviceEnv = JSON.parse(process.env[`${prefix}_ENV`] ?? '{}');
  assert.ok(serviceEnv.SYNCWAVE_NATS_URL, `provide the isolated ${role} configuration`);
  const log = await open(path.join(directory, `${role.toLowerCase()}.log`), 'wx');
  const baseEnv = Object.fromEntries(Object.entries(process.env).filter(([name]) =>
    !name.startsWith('SYNCWAVE_') && !name.startsWith('OPENAI_API_KEY')));
  const child = spawn(executable, [], {
    env: { ...baseEnv, ...serviceEnv, ...overrides, SYNCWAVE_BIND: new URL(origin).host },
    windowsHide: true, stdio: ['ignore', log.fd, log.fd],
  });
  const exit = once(child, 'exit');
  void exit.catch(() => {});
  t.after(async () => {
    try {
      if (child.exitCode === null && child.signalCode === null && child.pid) child.kill();
      await exit;
    } finally {
      await log.close();
    }
  });
  const deadline = Date.now() + 20000;
  while (Date.now() < deadline) {
    assert.ok(child.pid && child.exitCode === null, `${role} failed to start`);
    const ready = await fetch(`${origin}/health/ready`, { signal: AbortSignal.timeout(1000) }).catch(() => null);
    if (ready?.ok) return;
    await delay(100);
  }
  assert.fail(`${role} did not become ready`);
}

test('a Files reservation transport failure preserves same-key recovery on real HTTP and WS', { timeout: 180000 }, async t => {
  assert.equal(process.platform, 'win32');
  assert.deepEqual(services, {
    identity: 'http://127.0.0.1:38101', collaboration: 'http://127.0.0.1:38102',
    realtime: packedCandidate ? gateway : 'http://127.0.0.1:38103',
    realtimeB: packedCandidate ? 'http://127.0.0.1:39298' : 'http://127.0.0.1:38104',
    files: 'http://127.0.0.1:38105',
  });
  const files = await startFilesTransport(t);
  await startFaultService(t, 'COLLABORATION', collaboration, {
    SYNCWAVE_FILES_INTERNAL_URL: files.url, SYNCWAVE_SNOWFLAKE_INSTANCE_ID: '7620',
    ...(packedCandidate ? { SYNCWAVE_MESSAGE_SHARDS: '32' } : {}),
  });
  await startFaultService(t, 'GATEWAY', gateway, {
    SYNCWAVE_COLLABORATION_INTERNAL_URL: collaboration, SYNCWAVE_SNOWFLAKE_INSTANCE_ID: '7621',
    SYNCWAVE_NODE_ID: 'native-files-reserve-fault',
  });

  const png = await readFile(new URL('../../syncwave-rust/deploy/sticker-packs/fluent-v1/fluent-everyday/party_popper.png', import.meta.url));
  const password = 'reservation failure fixture only';
  const suffix = uniqueSuffix();
  const names = ['reserve_a_', 'reserve_b_'].map(prefix => prefix + suffix);
  await Promise.all(names.map(name => registerApi(name, password)));
  const [sender, recipient] = await Promise.all(names.map(name => loginApi(name, password)));
  await makeFriends(sender.access_token, recipient.access_token, recipient.user.id);
  let room;
  if (packedCandidate) {
    for (let attempt = 0; attempt < 40; attempt += 1) {
      const candidate = await createGroup(sender.access_token, `Files reserve ${suffix} ${attempt}`, [recipient.user.id]);
      let hash = 14695981039346656037n;
      for (const byte of Buffer.from(candidate.id)) hash = BigInt.asUintN(64, (hash ^ BigInt(byte)) * 1099511628211n);
      if (hash % 32n < 16n) continue;
      room = candidate;
      break;
    }
    assert.ok(room, 'reservation fixture needs a room owned by the isolated candidate');
  } else {
    room = await createDirect(sender.access_token, recipient.user.id);
  }
  const batches = [1, 5, 10, 1, 5, 10, 1, 5, 10, 5];
  const senderSocket = await openGatewaySocket(gateway, sender.access_token);
  const receiverSocket = await openGatewaySocket(services.realtimeB, recipient.access_token);
  t.after(() => { senderSocket.close(); receiverSocket.close(); });
  const deliveries = (packedCandidate ? [senderSocket, receiverSocket] : [receiverSocket]).map(socket => {
    const seen = new Map();
    socket.addEventListener('message', event => {
      const frame = typeof event.data === 'string' ? parseServerFrame(event.data) : null;
      if (frame?.type !== 'message.created' || frame.data.room_id !== room.id) return;
      const key = frame.data.client_msg_id;
      const records = seen.get(key) ?? [];
      records.push(frame.data.message_id);
      seen.set(key, records);
    });
    return seen;
  });
  for (const socket of [senderSocket, receiverSocket]) {
    const existing = Math.max(getEventListeners(socket, 'close').length, getEventListeners(socket, 'message').length);
    setMaxListeners(existing + Math.max(...batches), socket);
  }
  async function viaHttp(body) {
    const reply = await fetch(`${collaboration}/v1/rooms/${room.id}/messages`, {
      method: 'POST', headers: bearer(sender.access_token), body: JSON.stringify(body), signal: AbortSignal.timeout(12000),
    });
    return { status: reply.status, body: await reply.json() };
  }
  async function viaSocket(body) {
    const requestId = randomBytes(12).toString('hex');
    const reply = waitForGatewayFrame(senderSocket, frame => frame.request_id === requestId &&
      ['error', 'message.accepted'].includes(frame.type));
    senderSocket.send(JSON.stringify({ type: 'message.send', version: 5, request_id: requestId, room_id: room.id, ...body }));
    return (await reply).frame;
  }
  const waitDelivered = key => waitForGatewayFrame(receiverSocket, frame =>
    frame.type === 'message.created' && frame.data.room_id === room.id && frame.data.client_msg_id === key);
  const readAfter = after => api('collaboration', `/v1/rooms/${room.id}/messages?after_seq=${after}&limit=50`, {
    headers: bearer(recipient.access_token), signal: AbortSignal.timeout(5000),
  });
  async function sendText(content) {
    const key = randomBytes(16).toString('hex');
    const [received, accepted] = await Promise.all([waitDelivered(key), viaHttp({
      client_msg_id: key, content_type: 'text/plain', content,
    })]);
    assert.equal(accepted.status, 200);
    const durable = await waitForPersisted(sender.access_token, room.id, key);
    assert.equal(durable.message_id, accepted.body.message_id);
    assert.equal(received.frame.data.message_id, durable.message_id);
    return durable;
  }

  const recoveredReferences = [];
  let lastSequence = 0;
  for (const [index, concurrency] of batches.entries()) {
    const round = index + 1;
    const upload = await api('files', '/v1/files', {
      method: 'POST', headers: { authorization: `Bearer ${sender.access_token}`, 'content-type': 'image/png',
        'x-syncwave-purpose': 'message', 'x-syncwave-filename': `reserve-fixture-${round}.png` }, body: png,
    });
    assert.match(upload.id, /^[1-9][0-9]{0,18}$/);
    const requests = Array.from({ length: concurrency }, () => ({
      client_msg_id: randomBytes(16).toString('hex'), content_type: 'image',
      content: JSON.stringify({ file_id: upload.id }),
    }));
    const failingTransport = round % 2 === 0 ? 'ws' : 'http';
    const interruptedBefore = files.interrupted;
    files.setUnavailable(true);
    try {
      await Promise.all(requests.map(async body => {
        if (failingTransport === 'http') {
          const failed = await viaHttp(body);
          assert.equal(failed.status, 503);
          assert.equal(failed.body.error.code, 'dependency_unavailable');
        } else {
          const failed = await viaSocket(body);
          assert.equal(failed.type, 'error');
          assert.equal(failed.code, 'dependency_unavailable');
        }
      }));
      assert.equal(files.interrupted - interruptedBefore, concurrency);
      const text = await sendText('synthetic text while Files reservation is unavailable');
      assert.equal(text.room_seq, lastSequence + 1);
      assert.deepEqual((await readAfter(lastSequence)).items.map(item => item.id), [text.message_id]);
      lastSequence = text.room_seq;
    } finally {
      files.setUnavailable(false);
    }
    const recovered = await Promise.all(requests.map(async body => {
      const key = body.client_msg_id;
      const [received, retried] = await Promise.all([
        waitDelivered(key), failingTransport === 'http' ? viaSocket(body) : viaHttp(body),
      ]);
      if (failingTransport === 'http') assert.equal(retried.type, 'message.accepted');
      else assert.equal(retried.status, 200);
      const durable = await waitForPersisted(sender.access_token, room.id, key);
      assert.equal(durable.message_id, failingTransport === 'http' ? retried.message_id : retried.body.message_id);
      assert.equal(received.frame.data.message_id, durable.message_id);
      assert.equal(received.frame.data.room_seq, durable.room_seq);
      assert.deepEqual(JSON.parse(received.frame.data.content), { file_id: upload.id });
      recoveredReferences.push({ message_id: durable.message_id, client_msg_id: key, file_id: upload.id });
      return [durable.message_id, key, durable.room_seq];
    }));
    recovered.sort((left, right) => left[2] - right[2]);
    assert.deepEqual(recovered.map(row => row[2]), Array.from({ length: concurrency }, (_, item) => lastSequence + item + 1));
    assert.deepEqual((await readAfter(lastSequence)).items.map(item => [item.id, item.client_msg_id, item.room_seq]), recovered);
    lastSequence += concurrency;
    console.log(JSON.stringify({ round, concurrency, failingTransport, recovered: recovered.length,
      textWhileUnavailable: true, lastSequence }));
  }
  const markerText = 'reservation recovery boundary';
  const [, marker] = await Promise.all([
    packedCandidate ? waitForGatewayFrame(senderSocket, frame => frame.type === 'message.created'
      && frame.data.room_id === room.id && frame.data.content === markerText) : undefined,
    sendText(markerText),
  ]);
  assert.equal(marker.room_seq, lastSequence + 1);
  assert.equal(files.interrupted, recoveredReferences.length);
  for (const { client_msg_id: key, message_id: id } of recoveredReferences) {
    for (const seen of deliveries) assert.deepEqual(seen.get(key), [id]);
  }
  const imageSends = recoveredReferences.length * 2;
  assert.ok(imageSends >= 100);
  console.log(JSON.stringify({ faultWindows: batches.length, interrupted: files.interrupted,
    recovered: recoveredReferences.length, endpointDeliveries: recoveredReferences.length * deliveries.length,
    imageSends, textSends: batches.length + 1, duplicateDelivery: 0, lastSequence: marker.room_seq }));
  await writeFile(path.join(process.env.SYNCWAVE_TEST_RESERVE_LOG_DIR, 'verify-fixture.json'), JSON.stringify({
    room_id: room.id, owner_id: sender.user.id, references: recoveredReferences,
  }), { flag: 'wx' });
});
