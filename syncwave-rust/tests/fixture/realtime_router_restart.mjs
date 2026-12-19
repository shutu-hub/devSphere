// G2 Router restart/durable recovery fixture.
// Real PostgreSQL/Outbox Worker/JetStream/Redis/Redis leases/two Gateways:
// stop the single Router while clients stay connected, send real messages
// (persisted + published to JetStream but not routed), then restart the Router.
// The durable consumer must resume and deliver the queued events without a
// fabricated client recovery or data loss.
import crypto from 'node:crypto';
import { execFileSync } from 'node:child_process';
import { makeFriends } from './g2_friend.mjs';

const identityBase = process.env.SYNCWAVE_REALTIME_IDENTITY_ENDPOINT ?? 'http://127.0.0.1:17001';
const collaborationBase =
  process.env.SYNCWAVE_REALTIME_COLLABORATION_ENDPOINT ?? 'http://127.0.0.1:17002';
const gatewayA = process.env.SYNCWAVE_REALTIME_GATEWAY_A ?? 'ws://127.0.0.1:17003';
const gatewayB = process.env.SYNCWAVE_REALTIME_GATEWAY_B ?? 'ws://127.0.0.1:17004';
const ROUTER_CONTAINER = 'syncwave-s1-router-app';
const WS_SUBPROTOCOL = 'syncwave.ws.v3';
const password = 'correct horse battery';
const unique = prefix => `${prefix}${crypto.randomBytes(8).toString('hex')}`;

function assert(condition, message) {
  if (!condition) throw new Error(message);
}

function docker(...args) {
  return execFileSync('wsl', ['-d', 'Ubuntu-22.04', '--exec', 'docker', ...args], {
    encoding: 'utf8',
    stdio: ['ignore', 'pipe', 'pipe'],
  });
}

async function request(base, method, pathName, token, body) {
  const headers = { Accept: 'application/json' };
  if (body !== undefined) headers['Content-Type'] = 'application/json';
  if (token) headers.Authorization = `Bearer ${token}`;
  const response = await fetch(`${base}${pathName}`, {
    method,
    headers,
    body: body === undefined ? undefined : JSON.stringify(body),
    signal: AbortSignal.timeout(20_000),
  });
  const text = await response.text();
  let json = null;
  if (text) {
    try {
      json = JSON.parse(text);
    } catch {
      json = null;
    }
  }
  return { status: response.status, json, text };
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
    device: { name: 'G2 router restart', platform: 'test' },
  });
  assert(loggedIn.status === 200, `login failed ${loggedIn.status}`);
  return { id: loggedIn.json.user.id, username, token: loggedIn.json.access_token };
}

function openSocket(account, gateway, label) {
  return new Promise(async (resolve, reject) => {
    try {
      const issued = await request(identityBase, 'POST', '/v1/auth/ws-ticket', account.token);
      assert(issued.status === 200, `ws ticket failed ${issued.status}`);
      const socket = new WebSocket(
        `${gateway}/ws?ticket=${encodeURIComponent(issued.json.ticket)}`,
        [WS_SUBPROTOCOL],
      );
      const frames = [];
      let closed = null;
      let protocolError = null;
      socket.addEventListener('open', () => {
        if (socket.protocol !== WS_SUBPROTOCOL) {
          protocolError = `negotiated subprotocol ${socket.protocol}`;
        }
      });
      socket.addEventListener('message', event => {
        try {
          frames.push(JSON.parse(event.data));
        } catch {
          frames.push({ type: '__invalid_json__', version: null });
        }
      });
      socket.addEventListener('close', event => {
        closed = { code: event.code, reason: event.reason };
      });
      socket.addEventListener('error', () => reject(new Error(`${label} WebSocket error`)));
      socket.addEventListener('open', () =>
        resolve({
          label,
          socket,
          frames,
          closed: () => closed,
          protocolError: () => protocolError,
          async waitFor(predicate, timeoutMs = 25_000) {
            const started = Date.now();
            while (Date.now() - started < timeoutMs) {
              if (protocolError) throw new Error(`${label}: ${protocolError}`);
              const found = frames.find(predicate);
              if (found) return found;
              if (closed) throw new Error(`${label} closed ${closed.code}`);
              await new Promise(done => setTimeout(done, 25));
            }
            throw new Error(`${label} timed out waiting for frame`);
          },
        }),
      );
    } catch (error) {
      reject(error);
    }
  });
}

let routerStopped = false;
const owner = await user('rro');
const member = await user('rrm');
await makeFriends(collaborationBase, owner, member);
const created = await request(collaborationBase, 'POST', '/v1/rooms', owner.token, {
  type: 'group',
  name: `G2 router restart ${Date.now()}`,
  member_ids: [member.id],
});
assert(created.status === 201, `group create failed ${created.status}`);
const roomId = created.json.id;

const ownerClient = await openSocket(owner, gatewayA, 'owner@A');
const memberClient = await openSocket(member, gatewayB, 'member@B');
const readyFrames = await Promise.all([
  ownerClient.waitFor(frame => frame.type === 'connection.ready'),
  memberClient.waitFor(frame => frame.type === 'connection.ready'),
]);
for (const ready of readyFrames) {
  if (ready.version !== 3) throw new Error(`ready version ${ready.version}`);
}

async function send(client, requestId, content) {
  client.socket.send(
    JSON.stringify({
      type: 'message.send',
      version: 3,
      request_id: requestId,
      room_id: roomId,
      client_msg_id: `rr-${requestId}-${crypto.randomBytes(6).toString('hex')}`,
      content_type: 'text/plain',
      content,
    }),
  );
  return client.waitFor(
    frame => frame.type === 'message.persisted' && frame.request_id === requestId,
  );
}

let results = {};
try {
  const before = await send(ownerClient, 'rr-before', 'before router restart');
  await ownerClient.waitFor(
    frame => frame.type === 'message.created' && frame.data?.message_id === before.message_id,
  );
  await memberClient.waitFor(
    frame => frame.type === 'message.created' && frame.data?.message_id === before.message_id,
  );

  // Stop the single real Router; both client sockets stay connected through the
  // real Gateways. The real Outbox Worker still publishes durable events.
  docker('stop', '-t', '6', ROUTER_CONTAINER);
  routerStopped = true;

  const queued = [
    await send(ownerClient, 'rr-q1', 'queued while router down 1'),
    await send(ownerClient, 'rr-q2', 'queued while router down 2'),
  ];
  await new Promise(done => setTimeout(done, 1_500));
  for (const message of queued) {
    assert(
      !ownerClient.frames.some(
        frame => frame.type === 'message.created' && frame.data?.message_id === message.message_id,
      ),
      'message must not be routed while Router is down',
    );
    assert(
      !memberClient.frames.some(
        frame => frame.type === 'message.created' && frame.data?.message_id === message.message_id,
      ),
      'message must not be routed to member while Router is down',
    );
  }
  assert(ownerClient.closed() === null && memberClient.closed() === null, 'sockets stay connected while Router is down');

  docker('start', ROUTER_CONTAINER);
  routerStopped = false;

  for (const message of queued) {
    await ownerClient.waitFor(
      frame => frame.type === 'message.created' && frame.data?.message_id === message.message_id,
    );
    await memberClient.waitFor(
      frame => frame.type === 'message.created' && frame.data?.message_id === message.message_id,
    );
  }
  assert(
    ownerClient.frames.every(frame => frame.version === 3),
    'queued deliveries must remain protocol v3',
  );
  assert(
    ownerClient.socket.protocol === WS_SUBPROTOCOL && memberClient.socket.protocol === WS_SUBPROTOCOL,
    'both clients must negotiate the v3 subprotocol',
  );
  results = {
    room_id: roomId,
    ws_protocol: 3,
    ws_subprotocol: WS_SUBPROTOCOL,
    queued_message_ids: queued.map(message => message.message_id),
    queued_room_seqs: queued.map(message => message.room_seq),
    no_delivery_while_router_down: true,
    durable_redelivery_after_router_restart: true,
    clients_stayed_connected: true,
  };
} finally {
  if (routerStopped) {
    try {
      docker('start', ROUTER_CONTAINER);
    } catch (error) {
      results.router_restore_error = String(error.message);
    }
  }
  ownerClient.socket.close(1000, 'G2 router restart complete');
  memberClient.socket.close(1000, 'G2 router restart complete');
  await new Promise(done => setTimeout(done, 300));
}
assert(!results.router_restore_error, 'router was not restored');
console.log(JSON.stringify(results, null, 2));
