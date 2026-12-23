import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import { readFile } from 'node:fs/promises';
import path from 'node:path';
import test from 'node:test';
import { setTimeout as delay } from 'node:timers/promises';
import { api, bearer, createGroup, loginApi, makeFriends, registerApi, services, uniqueSuffix } from './chat-helpers.mjs';
import { openGatewaySocket, waitForGatewayFrame } from './chat-wire-fixture.mjs';

test('the Redis string index merges two real Gateway sessions and prunes a retired lease', { timeout: 90000 }, async t => {
  const fixture = process.env.SYNCWAVE_TEST_NATIVE_FIXTURE;
  assert.ok(fixture && path.isAbsolute(fixture) && path.basename(fixture) === 'fixture');
  for (const [service, port] of [['identity', 38101], ['collaboration', 38102], ['realtime', 38103], ['realtimeB', 38104]]) {
    assert.equal(services[service], `http://127.0.0.1:${port}`);
  }
  const local = JSON.parse(await readFile(path.join(fixture, 'fixture-private.json'), 'utf8'));
  const cli = path.resolve(fixture, '../native-assets/redis/Redis-7.4.7-Windows-x64-msys2/redis-cli.exe');
  const redis = (...args) => execFileSync(cli, ['--raw', '-h', '127.0.0.1', '-p', '38379', '--user', 'realtime', ...args], {
    encoding: 'utf8', timeout: 5000, windowsHide: true, env: { ...process.env, REDISCLI_AUTH: local.REDIS_REALTIME_PASSWORD },
  }).trim();

  const suffix = uniqueSuffix();
  const senderName = `lease_a_${suffix}`;
  const recipientName = `lease_b_${suffix}`;
  const password = 'Lease index test password 2026!';
  await registerApi(senderName, password);
  const recipient = await registerApi(recipientName, password);
  const sender = await loginApi(senderName, password);
  const [first, second] = await Promise.all(['A', 'B'].map(name => api('identity', '/v1/auth/login', {
    method: 'POST', headers: { 'content-type': 'application/json' }, signal: AbortSignal.timeout(5000),
    body: JSON.stringify({ username: recipientName, password, device: { name: `Index device ${name}`, platform: 'win32' } }),
  })));
  await makeFriends(sender.access_token, first.access_token, recipient.user.id);
  const room = await createGroup(sender.access_token, `Lease index ${suffix}`, [recipient.user.id]);
  const key = `syncwave:realtime:user:${recipient.user.id}:leases`;
  const values = () => {
    const raw = redis('GET', key);
    return raw ? JSON.parse(raw) : [];
  };

  async function waitForIndex(match) {
    const deadline = Date.now() + 8000;
    do {
      const current = values();
      if (match(current)) return current;
      await delay(100);
    } while (Date.now() < deadline);
    throw new Error('The actual Redis user index did not converge');
  }

  const [socketA, socketB] = await Promise.all([
    openGatewaySocket(services.realtime, first.access_token),
    openGatewaySocket(services.realtimeB, second.access_token),
  ]);
  t.after(() => { socketA.close(); socketB.close(); });
  const both = await waitForIndex(ids => ids.length === 2);
  assert.equal(new Set(both).size, 2);
  assert.ok(both.every(id => /^[1-9][0-9]{0,18}$/.test(id)));

  async function sendAndReceive(content, sockets) {
    const clientId = randomBytes(16).toString('hex');
    const received = Promise.all(sockets.map(socket => waitForGatewayFrame(socket, frame =>
      frame.type === 'message.created' && frame.data.room_id === room.id && frame.data.client_msg_id === clientId)));
    const [sent, frames] = await Promise.all([api('collaboration', `/v1/rooms/${room.id}/messages`, {
      method: 'POST', headers: bearer(sender.access_token), signal: AbortSignal.timeout(5000),
      body: JSON.stringify({ client_msg_id: clientId, content_type: 'text/plain', content,
        metadata: { not_offline_push: true } }),
    }), received]);
    for (const { frame } of frames) assert.equal(frame.data.message_id, sent.message_id);
  }

  await sendAndReceive(`两个设备同时收到 ${suffix}`, [socketA, socketB]);
  await sendAndReceive(`同一索引连续收到 ${suffix}`, [socketA, socketB]);
  socketA.close();
  const surviving = await waitForIndex(ids => ids.length === 1);
  const retired = both.find(id => !surviving.includes(id));
  assert.ok(retired);
  assert.equal(redis('GET', `syncwave:realtime:lease:${retired}`), '');

  // Recreate an orphaned index entry from a connection actually closed above.
  // Push should remove it without touching the live connection or its TTL.
  assert.equal(redis('SET', key, JSON.stringify([...surviving, retired]), 'KEEPTTL'), 'OK');
  await sendAndReceive(`另一个设备继续收到 ${suffix}`, [socketB]);
  assert.deepEqual(await waitForIndex(ids => ids.length === 1), surviving);
  assert.ok(Number(redis('TTL', key)) > 0);
  const replacement = await openGatewaySocket(services.realtime, first.access_token);
  t.after(() => replacement.close());
  const reconnected = await waitForIndex(ids => ids.length === 2);
  assert.ok(reconnected.includes(surviving[0]));
  assert.ok(!reconnected.includes(retired));
  await sendAndReceive(`重连后的设备都收到 ${suffix}`, [replacement, socketB]);
  replacement.close();
  await waitForIndex(ids => ids.length === 1 && ids[0] === surviving[0]);
  socketB.close();
  await waitForIndex(ids => ids.length === 0);
  assert.equal(redis('GET', key), '');
  console.log(JSON.stringify({ onlineSessions: both.length, afterFirstClose: surviving.length, retiredLeasePruned: true, lastCloseRemovesIndex: true }));
});
