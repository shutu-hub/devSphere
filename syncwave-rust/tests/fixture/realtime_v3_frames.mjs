// im-files WS protocol v3 frame fixture against an isolated v3 Gateway.
// Real Identity/Collaboration/Redis/NATS: v3 handshake, message.send ->
// message.persisted (version 3), duplicate ACK, conflict error frame (version 3,
// connection stays open), ping/pong and message.read -> read.updated (version 3).
// Routed message.created frames require the Router to also be v3 and are
// verified by realtime_smoke/security/... after the lead cutover window.
import crypto from 'node:crypto';
import { makeFriends } from './g2_friend.mjs';

const identityBase = process.env.SYNCWAVE_REALTIME_IDENTITY_ENDPOINT ?? 'http://127.0.0.1:17001';
const collaborationBase =
  process.env.SYNCWAVE_REALTIME_COLLABORATION_ENDPOINT ?? 'http://127.0.0.1:17002';
const gatewayHost = process.env.SYNCWAVE_REALTIME_GATEWAY_HOST ?? '127.0.0.1';
const gatewayPort = Number(process.env.SYNCWAVE_REALTIME_GATEWAY_A_PORT ?? 17003);
const gatewayUrl = `ws://${gatewayHost}:${gatewayPort}`;
const WS_SUBPROTOCOL = 'syncwave.ws.v3';
const password = 'correct horse battery';
const unique = prefix => `${prefix}${crypto.randomBytes(8).toString('hex')}`;

function assert(condition, message) {
  if (!condition) throw new Error(message);
}

async function request(base, method, path, token, body) {
  const headers = { Accept: 'application/json' };
  if (body !== undefined) headers['Content-Type'] = 'application/json';
  if (token) headers.Authorization = `Bearer ${token}`;
  const response = await fetch(`${base}${path}`, {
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
    device: { name: 'WS v3 frames', platform: 'test' },
  });
  assert(loggedIn.status === 200, `login failed ${loggedIn.status}`);
  return { id: loggedIn.json.user.id, token: loggedIn.json.access_token };
}

async function ticket(account) {
  const issued = await request(identityBase, 'POST', '/v1/auth/ws-ticket', account.token);
  assert(issued.status === 200, `ws-ticket failed ${issued.status}`);
  return issued.json.ticket;
}

function connectV3(wsTicket) {
  return new Promise((resolve, reject) => {
    const ws = new WebSocket(`${gatewayUrl}/ws?ticket=${encodeURIComponent(wsTicket)}`, [
      WS_SUBPROTOCOL,
    ]);
    const frames = [];
    let closed = null;
    ws.addEventListener('message', event => {
      try {
        frames.push(JSON.parse(event.data));
      } catch {
        frames.push({ type: '__invalid_json__', version: null });
      }
    });
    ws.addEventListener('close', event => {
      closed = { code: event.code, reason: event.reason };
    });
    ws.addEventListener('error', () => reject(new Error('v3 WebSocket handshake error')));
    ws.addEventListener('open', () =>
      resolve({
        ws,
        frames,
        closed: () => closed,
        async waitFor(predicate, timeoutMs = 15_000) {
          const started = Date.now();
          while (Date.now() - started < timeoutMs) {
            const found = frames.find(predicate);
            if (found) {
              assert(found.version === 3, `non-v3 frame ${found.type} version ${found.version}`);
              return found;
            }
            if (closed) throw new Error(`closed ${closed.code}`);
            await new Promise(done => setTimeout(done, 25));
          }
          throw new Error('frame timeout');
        },
      }),
    );
  });
}

const owner = await user('v3o');
const member = await user('v3m');
await makeFriends(collaborationBase, owner, member);
const created = await request(collaborationBase, 'POST', '/v1/rooms', owner.token, {
  type: 'group',
  name: `WS v3 frames ${Date.now()}`,
  member_ids: [member.id],
});
assert(created.status === 201, `create room failed ${created.status}`);
const roomId = created.json.id;

const client = await connectV3(await ticket(owner));
const ready = await client.waitFor(frame => frame.type === 'connection.ready');
assert(ready.version === 3, `ready version ${ready.version}`);
assert(client.ws.protocol === WS_SUBPROTOCOL, `subprotocol ${client.ws.protocol}`);

const clientMsgId = `v3-frame-${crypto.randomBytes(8).toString('hex')}`;
client.ws.send(
  JSON.stringify({
    type: 'message.send',
    version: 3,
    request_id: 'v3-send-1',
    room_id: roomId,
    client_msg_id: clientMsgId,
    content_type: 'text/plain',
    content: 'v3 frame sends through the real Collaboration service',
  }),
);
const persisted = await client.waitFor(
  frame => frame.type === 'message.persisted' && frame.request_id === 'v3-send-1',
);
assert(persisted.version === 3, 'persisted frame version');
assert(persisted.room_id === roomId, 'persisted room id');
assert(persisted.room_seq > 0, 'persisted room_seq');
assert(persisted.client_msg_id === clientMsgId, 'persisted client_msg_id');

client.ws.send(
  JSON.stringify({
    type: 'message.send',
    version: 3,
    request_id: 'v3-send-dup',
    room_id: roomId,
    client_msg_id: clientMsgId,
    content_type: 'text/plain',
    content: 'v3 frame sends through the real Collaboration service',
  }),
);
const duplicate = await client.waitFor(
  frame => frame.type === 'message.persisted' && frame.request_id === 'v3-send-dup',
);
assert(duplicate.message_id === persisted.message_id, 'duplicate must return the same message');
assert(duplicate.room_seq === persisted.room_seq, 'duplicate must return the same room_seq');

client.ws.send(
  JSON.stringify({
    type: 'message.send',
    version: 3,
    request_id: 'v3-send-conflict',
    room_id: roomId,
    client_msg_id: clientMsgId,
    content_type: 'text/plain',
    content: 'different content for the same client_msg_id',
  }),
);
const conflict = await client.waitFor(
  frame => frame.type === 'error' && frame.request_id === 'v3-send-conflict',
);
assert(conflict.version === 3, 'error frame version');
assert(conflict.code === 'message_conflict', `conflict code ${conflict.code}`);
assert(conflict.retryable === false, 'conflict must not be retryable');
assert(client.closed() === null, 'business error must keep the v3 connection open');

client.ws.send(JSON.stringify({ type: 'ping', version: 3, request_id: 'v3-ping' }));
const pong = await client.waitFor(
  frame => frame.type === 'pong' && frame.request_id === 'v3-ping',
);
assert(pong.version === 3, 'pong version');

client.ws.send(
  JSON.stringify({
    type: 'message.read',
    version: 3,
    request_id: 'v3-read',
    room_id: roomId,
    last_read_seq: persisted.room_seq,
  }),
);
const readUpdated = await client.waitFor(
  frame => frame.type === 'read.updated' && frame.request_id === 'v3-read',
);
assert(readUpdated.version === 3, 'read.updated version');
assert(readUpdated.room_id === roomId, 'read.updated room id');
assert(readUpdated.last_read_seq >= persisted.room_seq, 'read.updated last_read_seq');

assert(
  client.frames.every(frame => frame.version === 3),
  'all frames on the v3 connection must be version 3',
);
client.ws.close(1000, 'v3 frames complete');
await new Promise(resolve => setTimeout(resolve, 200));

console.log(
  JSON.stringify(
    {
      ws_protocol: 3,
      ws_subprotocol: WS_SUBPROTOCOL,
      room_id: roomId,
      send_persisted_version: persisted.version,
      duplicate_same_message: true,
      conflict_code: conflict.code,
      business_error_kept_connection: true,
      pong_version: pong.version,
      read_updated_version: readUpdated.version,
      all_frames_v3: true,
    },
    null,
    2,
  ),
);
