// S4 real WebSocket smoke against the running Identity, Collaboration,
// Outbox Worker, single Router and two real Gateways. No in-memory substitutes.
import crypto from 'node:crypto';
import { makeFriends } from './g2_friend.mjs';

const identityBase = process.env.SYNCWAVE_REALTIME_IDENTITY_ENDPOINT ?? 'http://127.0.0.1:17001';
const collaborationBase =
  process.env.SYNCWAVE_REALTIME_COLLABORATION_ENDPOINT ?? 'http://127.0.0.1:17002';
const gatewayA = process.env.SYNCWAVE_REALTIME_GATEWAY_A ?? 'ws://127.0.0.1:17003';
const gatewayB = process.env.SYNCWAVE_REALTIME_GATEWAY_B ?? 'ws://127.0.0.1:17004';
const WS_SUBPROTOCOL = 'syncwave.ws.v3';
const password = 'correct horse battery';
const unique = prefix => `${prefix}${crypto.randomBytes(8).toString('hex')}`;

async function request(base, method, path, token, body) {
  const headers = { Accept: 'application/json' };
  if (body !== undefined) headers['Content-Type'] = 'application/json';
  if (token) headers.Authorization = `Bearer ${token}`;
  const response = await fetch(`${base}${path}`, {
    method,
    headers,
    body: body === undefined ? undefined : JSON.stringify(body),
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
  return { status: response.status, json };
}

async function user(prefix) {
  const username = unique(prefix);
  const registered = await request(identityBase, 'POST', '/v1/auth/register', null, {
    username,
    password,
  });
  if (registered.status !== 201) throw new Error(`register failed: ${registered.status}`);
  const loggedIn = await request(identityBase, 'POST', '/v1/auth/login', null, {
    username,
    password,
    device: { name: 'S4 smoke', platform: 'test' },
  });
  if (loggedIn.status !== 200) throw new Error(`login failed: ${loggedIn.status}`);
  return {
    id: loggedIn.json.user.id,
    username,
    token: loggedIn.json.access_token,
  };
}

async function ticket(user) {
  const issued = await request(identityBase, 'POST', '/v1/auth/ws-ticket', user.token);
  if (issued.status !== 200) throw new Error(`ws-ticket failed: ${issued.status}`);
  return issued.json.ticket;
}

function connect(base, wsTicket, label) {
  const socket = new WebSocket(`${base}/ws?ticket=${encodeURIComponent(wsTicket)}`, [
    WS_SUBPROTOCOL,
  ]);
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
      frames.push({ type: '__invalid_json__' });
    }
  });
  socket.addEventListener('close', event => {
    closed = { code: event.code, reason: event.reason };
  });
  return {
    label,
    socket,
    frames,
    closed: () => closed,
    protocolError: () => protocolError,
    async waitFor(predicate, timeoutMs = 15_000) {
      const started = Date.now();
      while (Date.now() - started < timeoutMs) {
        if (protocolError) throw new Error(`${label}: ${protocolError}`);
        const found = frames.find(predicate);
        if (found) return found;
        if (closed) {
          throw new Error(`${label} closed ${closed.code} ${closed.reason}`);
        }
        await new Promise(resolve => setTimeout(resolve, 25));
      }
      throw new Error(`${label} timed out waiting for frame`);
    },
  };
}

function send(client, frame) {
  client.socket.send(JSON.stringify(frame));
}

const owner = await user('rto');
const member = await user('rtm');
const outsider = await user('rtx');
await makeFriends(collaborationBase, owner, member);
const created = await request(collaborationBase, 'POST', '/v1/rooms', owner.token, {
  type: 'group',
  name: `S4 smoke ${Date.now()}`,
  member_ids: [member.id],
});
if (created.status !== 201) throw new Error(`create room failed: ${created.status}`);
const roomId = created.json.id;

const ownerTicket = await ticket(owner);
const memberTicket = await ticket(member);
const outsiderTicket = await ticket(outsider);
const ownerWs = connect(gatewayA, ownerTicket, 'owner@A');
const memberWs = connect(gatewayB, memberTicket, 'member@B');
const outsiderWs = connect(gatewayA, outsiderTicket, 'outsider@A');
const [ownerReady, memberReady, outsiderReady] = await Promise.all([
  ownerWs.waitFor(frame => frame.type === 'connection.ready'),
  memberWs.waitFor(frame => frame.type === 'connection.ready'),
  outsiderWs.waitFor(frame => frame.type === 'connection.ready'),
]);
for (const [client, ready] of [
  ['owner@A', ownerReady],
  ['member@B', memberReady],
  ['outsider@A', outsiderReady],
]) {
  if (ready.version !== 3) throw new Error(`${client} ready version ${ready.version}`);
}
for (const client of [ownerWs, memberWs, outsiderWs]) {
  if (client.socket.protocol !== WS_SUBPROTOCOL) {
    throw new Error(`${client.label} subprotocol ${client.socket.protocol}`);
  }
}
console.log(
  JSON.stringify({
    phase: 'connected',
    owner_connection: ownerReady.connection_id,
    member_connection: memberReady.connection_id,
    outsider_connection: outsiderReady.connection_id,
  }),
);

const clientMsgId = `s4-${crypto.randomBytes(6).toString('hex')}`;
send(ownerWs, {
  type: 'message.send',
  version: 3,
  request_id: 'req-send-1',
  room_id: roomId,
  client_msg_id: clientMsgId,
  content_type: 'text/plain',
  content: 'real S4 smoke message',
});
const persisted = await ownerWs.waitFor(
  frame => frame.type === 'message.persisted' && frame.request_id === 'req-send-1',
);
const ownerCreated = await ownerWs.waitFor(
  frame => frame.type === 'message.created' && frame.data?.message_id === persisted.message_id,
);
const memberCreated = await memberWs.waitFor(
  frame => frame.type === 'message.created' && frame.data?.message_id === persisted.message_id,
);

let outsiderReceived = false;
try {
  await outsiderWs.waitFor(
    frame => frame.type === 'message.created' && frame.data?.message_id === persisted.message_id,
    1_500,
  );
  outsiderReceived = true;
} catch {
  outsiderReceived = false;
}

send(ownerWs, {
  type: 'message.send',
  version: 3,
  request_id: 'req-send-duplicate',
  room_id: roomId,
  client_msg_id: clientMsgId,
  content_type: 'text/plain',
  content: 'real S4 smoke message',
});
const duplicate = await ownerWs.waitFor(
  frame => frame.type === 'message.persisted' && frame.request_id === 'req-send-duplicate',
);
send(ownerWs, {
  type: 'message.send',
  version: 3,
  request_id: 'req-send-conflict',
  room_id: roomId,
  client_msg_id: clientMsgId,
  content_type: 'text/plain',
  content: 'different content',
});
const conflict = await ownerWs.waitFor(
  frame => frame.type === 'error' && frame.request_id === 'req-send-conflict',
);
send(ownerWs, { type: 'ping', version: 3, request_id: 'req-ping' });
const pong = await ownerWs.waitFor(
  frame => frame.type === 'pong' && frame.request_id === 'req-ping',
);
send(memberWs, {
  type: 'message.read',
  version: 3,
  request_id: 'req-read-1',
  room_id: roomId,
  last_read_seq: persisted.room_seq,
});
const readUpdated = await memberWs.waitFor(
  frame => frame.type === 'read.updated' && frame.request_id === 'req-read-1',
);

const result = {
  phase: 'routed',
  ws_protocol: 3,
  ws_subprotocol: WS_SUBPROTOCOL,
  room_id: roomId,
  owner_user_id: owner.id,
  member_user_id: member.id,
  persisted,
  duplicate_same_ack:
    duplicate.message_id === persisted.message_id &&
    duplicate.room_seq === persisted.room_seq &&
    duplicate.client_msg_id === persisted.client_msg_id,
  owner_created: ownerCreated,
  member_created: memberCreated,
  outsider_received: outsiderReceived,
  conflict,
  pong,
  read_updated: readUpdated,
  all_frames_v3: [ownerWs, memberWs, outsiderWs].every(client =>
    client.frames.every(frame => frame.version === 3),
  ),
};
if (!result.all_frames_v3) throw new Error('smoke observed a non-v3 server frame');
console.log(JSON.stringify(result, null, 2));
for (const client of [ownerWs, memberWs, outsiderWs]) {
  client.socket.close(1000, 'smoke complete');
}
await new Promise(resolve => setTimeout(resolve, 300));
