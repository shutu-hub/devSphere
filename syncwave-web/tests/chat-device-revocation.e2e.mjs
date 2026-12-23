import assert from 'node:assert/strict';
import { execFile } from 'node:child_process';
import path from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { promisify } from 'node:util';
import test from 'node:test';
import { createFixtureGroup, usesPackedCandidate } from './chat-candidate-fixture.mjs';
import { api, bearer, loginApi, makeFriends, registerApi, sendApi, services, uniqueSuffix, waitForPersisted } from './chat-helpers.mjs';
import { waitForGatewayFrame } from './chat-wire-fixture.mjs';
import { parseServerFrame, WS_SUBPROTOCOL } from '../src/shared/realtime/protocol.ts';

const run = promisify(execFile);

async function observe(endpoint, actor, sockets) {
  const { ticket } = await api('identity', '/v1/auth/ws-ticket', { method: 'POST', headers: bearer(actor.access_token) });
  const url = new URL('/ws', endpoint);
  url.protocol = 'ws:';
  url.searchParams.set('ticket', ticket);
  const socket = new WebSocket(url, [WS_SUBPROTOCOL]);
  sockets.push(socket);
  const messages = new Map();
  const closed = new Promise(resolve => socket.addEventListener('close', event => resolve({
    code: event.code, when: performance.now(),
  }), { once: true }));
  socket.addEventListener('message', event => {
    const frame = typeof event.data === 'string' ? parseServerFrame(event.data) : null;
    if (frame?.type !== 'message.created') return;
    const messagesForKey = messages.get(frame.data.client_msg_id) ?? [];
    messagesForKey.push(frame.data.message_id);
    messages.set(frame.data.client_msg_id, messagesForKey);
  });
  const { frame } = await waitForGatewayFrame(socket, candidate => candidate.type === 'connection.ready');
  assert.equal(frame.user_id, actor.user.id);
  return { socket, closed, messages, id: frame.connection_id };
}

async function leaseExists(connectionId) {
  const redisCli = process.env.SYNCWAVE_TEST_REVOCATION_REDIS_CLI;
  const redis = new URL(process.env.SYNCWAVE_TEST_REVOCATION_REDIS_URL);
  assert.ok(path.isAbsolute(redisCli));
  assert.equal(redis.protocol, 'redis:');
  assert.equal(redis.host, '127.0.0.1:39879');
  const env = { PATH: process.env.PATH, SystemRoot: process.env.SystemRoot, REDISCLI_AUTH: decodeURIComponent(redis.password) };
  const { stdout } = await run(redisCli,
    ['-h', redis.hostname, '-p', redis.port, '--user', decodeURIComponent(redis.username), '--raw',
      'GET', `syncwave:realtime:lease:${connectionId}`],
    { windowsHide: true, timeout: 2000, env, encoding: 'buffer' });
  assert.ok(!/^(?:ERR|NOPERM|NOAUTH|WRONGPASS)\b/.test(stdout.toString()), 'Redis rejected the lease probe');
  return stdout.length > 2;
}

test('ten revoked device sessions close and cannot reconnect while other devices receive', { timeout: 180000 }, async t => {
  assert.equal(process.platform, 'win32');
  assert.ok(usesPackedCandidate, 'use the isolated packed candidate for device revocation');
  const suffix = uniqueSuffix();
  const password = 'Device revocation fixture 2026!';
  const senderName = `rev_sender_${suffix}`;
  await registerApi(senderName, password);
  const sender = await loginApi(senderName, password);
  const devices = [];
  for (let index = 0; index < 10; index += 1) {
    const name = `rev_device_${suffix}_${index}`;
    const user = await registerApi(name, password);
    const keeper = await loginApi(name, password);
    const revoke = await loginApi(name, password);
    await makeFriends(sender.access_token, keeper.access_token, user.user.id);
    devices.push({ name, keeper, revoke });
  }
  const room = await createFixtureGroup(sender.access_token, `Device revocation ${suffix}`, devices.map(actor => actor.keeper.user.id));
  const sockets = [];
  t.after(() => sockets.forEach(socket => socket.close()));
  await Promise.all(devices.map(async actor => {
    const [keeper, revoked, session] = await Promise.all([
      observe(services.realtime, actor.keeper, sockets),
      observe(services.realtimeB, actor.revoke, sockets),
      api('identity', '/v1/auth/sessions', { headers: bearer(actor.revoke.access_token) }),
    ]);
    actor.keeperSocket = keeper;
    actor.revokedSocket = revoked;
    actor.session = session.current_session_id;
    assert.match(actor.session, /^[1-9][0-9]{0,18}$/);
    assert.ok(await leaseExists(revoked.id), 'revoked connection had a real lease before logout');
  }));

  await Promise.all(devices.map(async actor => {
    const started = performance.now();
    const response = await fetch(`${services.identity}/v1/auth/logout`, {
      method: 'POST', headers: bearer(actor.keeper.access_token), body: JSON.stringify({ session_id: actor.session }),
      signal: AbortSignal.timeout(5000),
    });
    assert.equal(response.status, 204);
    const closed = await Promise.race([actor.revokedSocket.closed, delay(30000, null, { ref: false })]);
    assert.ok(closed, 'revoked connection did not close within the frozen discovery window');
    assert.equal(closed.code, 4401);
    actor.closeMs = closed.when - started;
    assert.ok(actor.closeMs <= 30000);
    for (let i = 0; i < 10; i += 1) {
      const ticket = await fetch(`${services.identity}/v1/auth/ws-ticket`, {
        method: 'POST', headers: bearer(actor.revoke.access_token), signal: AbortSignal.timeout(5000),
      });
      assert.equal(ticket.status, 401);
      await ticket.body?.cancel();
    }
  }));

  const cleanupDeadline = Date.now() + 5000;
  let remaining;
  do {
    remaining = (await Promise.all(devices.map(actor => leaseExists(actor.revokedSocket.id)))).filter(Boolean).length;
    if (!remaining) break;
    await delay(100);
  } while (Date.now() < cleanupDeadline);
  assert.equal(remaining, 0, 'revoked connections still have active leases');

  const newLogin = await loginApi(devices[0].name, password);
  const reopened = await observe(services.realtimeB, newLogin, sockets);
  assert.notEqual(reopened.id, devices[0].revokedSocket.id);
  const eligible = [...devices.map(actor => actor.keeperSocket), reopened];
  const accepted = await sendApi(sender.access_token, room.id, 'post revocation candidate marker');
  const terminal = await waitForPersisted(sender.access_token, room.id, accepted.client_msg_id);
  const deadline = Date.now() + 10000;
  while (!eligible.every(actor => actor.messages.has(accepted.client_msg_id)) && Date.now() < deadline) await delay(100);
  for (const actor of eligible) assert.deepEqual(actor.messages.get(accepted.client_msg_id), [terminal.message_id]);
  for (const actor of devices) assert.ok(!actor.revokedSocket.messages.has(accepted.client_msg_id));
  console.log(JSON.stringify({ revoked: devices.length, deniedNewTickets: 100, closedWith: 4401,
    slowestCloseMs: Math.round(Math.max(...devices.map(actor => actor.closeMs))),
    eligibleDeliveries: eligible.length, revokedDeliveries: 0, newConnectionOnGatewayB: true }));
});
