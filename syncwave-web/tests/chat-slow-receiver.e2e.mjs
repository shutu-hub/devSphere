import assert from 'node:assert/strict';
import { randomBytes } from 'node:crypto';
import { setTimeout as delay } from 'node:timers/promises';
import test from 'node:test';
import WebSocket from 'ws';
import { parseServerFrame, WS_SUBPROTOCOL } from '../src/shared/realtime/protocol.ts';
import { api, bearer, createGroup, loginApi, makeFriends, registerApi, services, uniqueSuffix } from './chat-helpers.mjs';

const packedCandidate = process.env.SYNCWAVE_TEST_SLOW_PACKED_CANDIDATE === '1';

function checkGateways() {
  assert.equal(services.realtime, packedCandidate ? 'http://127.0.0.1:39297' : 'http://127.0.0.1:38103');
  assert.equal(services.realtimeB, packedCandidate ? 'http://127.0.0.1:39298' : 'http://127.0.0.1:38104');
  if (packedCandidate) assert.equal(services.collaboration, 'http://127.0.0.1:39296');
}

async function createFixtureRoom(token, name, members) {
  if (!packedCandidate) return createGroup(token, name, members);
  for (let attempt = 0; attempt < 40; attempt += 1) {
    const room = await createGroup(token, `${name} ${attempt}`, members);
    let hash = 14695981039346656037n;
    for (const byte of Buffer.from(room.id)) hash = BigInt.asUintN(64, (hash ^ BigInt(byte)) * 1099511628211n);
    if (hash % 32n >= 16n) return room;
  }
  assert.fail('slow or revoked fixture room not owned by the isolated candidate');
}

async function waitFor(check, message, duration = 10000) {
  const deadline = Date.now() + duration;
  do {
    const result = await check();
    if (result) return result;
    await delay(50);
  } while (Date.now() < deadline);
  throw new Error(message);
}

async function connect(endpoint, login, onMessage) {
  const { ticket } = await api('identity', '/v1/auth/ws-ticket', { method: 'POST', headers: bearer(login.access_token) });
  const url = new URL('/ws', endpoint);
  url.protocol = 'ws:';
  url.searchParams.set('ticket', ticket);
  const connection = new WebSocket(url, [WS_SUBPROTOCOL], { handshakeTimeout: 6000 });
  let ready = false;
  connection.on('error', () => {});
  connection.on('message', body => {
    const frame = parseServerFrame(body.toString());
    if (frame?.type === 'connection.ready') ready = true;
    if (frame?.type === 'message.created') onMessage?.(frame.data);
  });
  try {
    await waitFor(() => ready, 'No real Gateway ready frame');
    return connection;
  } catch (error) {
    connection.terminate();
    throw error;
  }
}

test('ten stalled sockets cannot block a healthy Gateway or lose persistent history', { timeout: 240000 }, async t => {
  checkGateways();
  const suffix = uniqueSuffix();
  const password = 'Real slow socket fixture 2026!';
  const accounts = [];
  for (const kind of ['send', 'active', 'stalled']) {
    const account = `slow_${kind}_${suffix}`;
    await registerApi(account, password);
    accounts.push(await loginApi(account, password));
  }
  const [sender, active, stalled] = accounts;
  for (const receiver of [active, stalled]) {
    await makeFriends(sender.access_token, receiver.access_token, receiver.user.id);
  }
  const room = await createFixtureRoom(sender.access_token, `Slow socket ${suffix}`, [active.user.id, stalled.user.id]);
  const seen = [];
  const healthy = await connect(services.realtime, active, data => {
    if (data.room_id === room.id) seen.push([data.client_msg_id, data.room_seq]);
  });
  t.after(() => healthy.terminate());

  const wireContent = '\u0001'.repeat(64 * 1024);
  let lastSequence = 0;
  for (let round = 1; round <= 10; round += 1) {
    const blocked = await connect(services.realtimeB, stalled);
    let serverClosed = false;
    blocked.once('close', () => { serverClosed = true; });
    blocked.pause();
    try {
      const keys = [];
      for (let count = 0; count < 10; count += 1) {
        const id = randomBytes(16).toString('hex');
        const reply = await api('collaboration', `/v1/rooms/${room.id}/messages`, {
          method: 'POST', headers: bearer(sender.access_token), signal: AbortSignal.timeout(10000),
          body: JSON.stringify({ client_msg_id: id, content_type: 'text/plain', content: wireContent,
            metadata: { not_offline_push: true },
          }),
        });
        assert.equal(reply.client_msg_id, id);
        keys.push(id);
      }
      await waitFor(() => seen.length >= lastSequence + keys.length, 'The other Gateway did not receive the complete burst');
      assert.deepEqual(seen.slice(lastSequence), keys.map((key, index) => [key, lastSequence + index + 1]));
      assert.equal(healthy.readyState, WebSocket.OPEN);

      // Keep the native TCP receive window blocked past the default write deadline.
      await delay(5250);
      blocked.resume();
      await waitFor(() => serverClosed, 'Gateway B did not disconnect the slow socket', 9000);
      const finalKey = keys.at(-1);
      const params = new URLSearchParams({ room_id: room.id, client_msg_id: finalKey });
      const terminal = await waitFor(async () => {
        const result = await api('collaboration', `/v1/messages/send-status?${params}`, { headers: bearer(sender.access_token) });
        return result.state === 'persisted' ? result : null;
      }, 'The burst did not reach durable history');
      assert.equal(terminal.room_seq, lastSequence + keys.length);
      const recovered = await connect(services.realtimeB, stalled);
      recovered.close();
      const history = [];
      let cursor = lastSequence;
      for (let page = 0; page < keys.length; page += 1) {
        const response = await api('collaboration', `/v1/rooms/${room.id}/messages?after_seq=${cursor}&limit=10`, {
          headers: bearer(stalled.access_token),
        });
        history.push(...response.items);
        if (!response.has_more) break;
        assert.ok(response.next_after_seq > cursor);
        cursor = response.next_after_seq;
      }
      assert.deepEqual(history.map(item => item.client_msg_id), keys);
      assert.deepEqual(history.map(item => item.room_seq), keys.map((_, index) => lastSequence + index + 1));
      lastSequence = terminal.room_seq;
      console.log(JSON.stringify({ round, accepted: keys.length, healthyReceived: keys.length, recovered: history.length }));
    } finally {
      blocked.terminate();
    }
  }
  assert.equal(lastSequence, 100);
});

test('ten removal races preserve the version fence and reject one hundred new sends', { timeout: 120000 }, async t => {
  checkGateways();
  const suffix = uniqueSuffix();
  const password = 'Real membership race fixture 2026!';
  const accounts = [];
  for (const kind of ['owner', 'member']) {
    const account = `race_${kind}_${suffix}`;
    await registerApi(account, password);
    accounts.push(await loginApi(account, password));
  }
  const [owner, member] = accounts;
  await makeFriends(owner.access_token, member.access_token, member.user.id);
  const room = await createFixtureRoom(owner.access_token, `Membership race ${suffix}`, [member.user.id]);
  const ownerSeen = new Map();
  const memberSeen = new Map();
  for (const [endpoint, actor, seen] of [[services.realtime, owner, ownerSeen], [services.realtimeB, member, memberSeen]]) {
    const socket = await connect(endpoint, actor, data => {
      if (data.room_id === room.id) seen.set(data.client_msg_id, data.room_seq);
    });
    t.after(() => socket.terminate());
  }

  async function send(actor, content) {
    const key = randomBytes(16).toString('hex');
    const response = await fetch(`${services.collaboration}/v1/rooms/${room.id}/messages`, {
      method: 'POST', headers: bearer(actor.access_token), signal: AbortSignal.timeout(6000),
      body: JSON.stringify({ client_msg_id: key, content_type: 'text/plain', content,
        metadata: { not_offline_push: true },
      }),
    });
    return { key, status: response.status, body: await response.json() };
  }

  const safeDenied = ({ status }) => status === 403 || status === 404;
  const revokedKeys = [];
  const postRemovalMarkers = [];
  for (let round = 1; round <= 10; round += 1) {
    if (round > 1) await api('collaboration', `/v1/rooms/${room.id}/members`, {
      method: 'POST', headers: bearer(owner.access_token), body: JSON.stringify({ user_id: member.user.id }),
    });
    const warm = await send(owner, `before removal ${round}`);
    assert.equal(warm.status, 200);
    await waitFor(() => memberSeen.has(warm.key), 'Rejoined member did not receive the permitted message');
    const members = await api('collaboration', `/v1/rooms/${room.id}/members`, { headers: bearer(owner.access_token) });
    const epoch = members.items.find(item => item.user_id === member.user.id)?.membership_epoch;
    assert.ok(epoch);
    const concurrency = [1, 5, 10][(round - 1) % 3];
    const sends = Array.from({ length: concurrency }, (_, index) => send(member, `racing removal ${round}/${index}`));
    const removal = api('collaboration', `/v1/rooms/${room.id}/members/${member.user.id}?expected_epoch=${epoch}`, {
      method: 'DELETE', headers: bearer(owner.access_token),
    });
    const [racing] = await Promise.all([Promise.all(sends), removal]);
    assert.ok(racing.every(reply => reply.status === 200 || safeDenied(reply)), 'A racing call had an unexpected status');
    revokedKeys.push(...racing.filter(safeDenied).map(reply => reply.key));

    for (let start = 0; start < 10; start += concurrency) {
      const denied = await Promise.all(Array.from({ length: Math.min(10 - start, concurrency) },
        (_, offset) => send(member, `after removal ${round}/${start + offset}`)));
      assert.ok(denied.every(safeDenied), `Member submitted after revocation: ${JSON.stringify(denied.map(reply => reply.status))}`);
      revokedKeys.push(...denied.map(reply => reply.key));
    }
    const inaccessible = await fetch(`${services.collaboration}/v1/rooms/${room.id}/messages?limit=1`, {
      headers: bearer(member.access_token), signal: AbortSignal.timeout(6000),
    });
    assert.ok(safeDenied(inaccessible));
    const marker = await send(owner, `authorized post-removal ${round}`);
    assert.equal(marker.status, 200);
    postRemovalMarkers.push(marker.key);
    await waitFor(() => ownerSeen.has(marker.key), 'The authorized participant missed the post-revocation message');
    assert.ok(postRemovalMarkers.every(key => !memberSeen.has(key)), 'A revoked member received a post-removal message');
    console.log(JSON.stringify({ round, concurrency, raced: racing.length, racedAccepted: racing.filter(reply => reply.status === 200).length,
      freshDenied: 10 }));
  }
  await delay(500);
  assert.ok(postRemovalMarkers.every(key => !memberSeen.has(key)));
  assert.ok(revokedKeys.every(key => !ownerSeen.has(key)));
  const params = new URLSearchParams({ room_id: room.id, client_msg_id: postRemovalMarkers.at(-1) });
  await waitFor(async () => {
    const outcome = await api('collaboration', `/v1/messages/send-status?${params}`, { headers: bearer(owner.access_token) });
    return outcome.state === 'persisted';
  }, 'The final permitted message did not become durable');
  const history = await api('collaboration', `/v1/rooms/${room.id}/messages?limit=100`, { headers: bearer(owner.access_token) });
  const durableKeys = new Set(history.items.map(item => item.client_msg_id));
  assert.ok(postRemovalMarkers.every(key => durableKeys.has(key)));
  assert.ok(revokedKeys.every(key => !durableKeys.has(key)));
});
