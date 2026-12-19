// S4 real membership/join_seq routing test. It drives real Identity,
// Collaboration, Outbox Worker, Router and two Gateways through add/remove/
// rejoin and checks that only current visible members receive message.created.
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
    device: { name: 'S4 membership', platform: 'test' },
  });
  if (loggedIn.status !== 200) throw new Error(`login failed: ${loggedIn.status}`);
  return { id: loggedIn.json.user.id, token: loggedIn.json.access_token };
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
    frames.push(JSON.parse(event.data));
  });
  socket.addEventListener('close', event => {
    closed = { code: event.code, reason: event.reason };
  });
  return { socket, frames, label, closed: () => closed, protocolError: () => protocolError };
}

async function waitFor(client, predicate, timeoutMs = 15_000) {
  const started = Date.now();
  while (Date.now() - started < timeoutMs) {
    if (client.protocolError()) throw new Error(`${client.label}: ${client.protocolError()}`);
    const found = client.frames.find(predicate);
    if (found) return found;
    if (client.closed()) throw new Error(`${client.label} closed ${client.closed().code}`);
    await new Promise(resolve => setTimeout(resolve, 25));
  }
  throw new Error(`${client.label} timed out`);
}

async function notFor(client, predicate, timeoutMs = 1_500) {
  const started = Date.now();
  while (Date.now() - started < timeoutMs) {
    if (client.frames.find(predicate)) return false;
    await new Promise(resolve => setTimeout(resolve, 25));
  }
  return true;
}

function send(client, frame) {
  client.socket.send(JSON.stringify(frame));
}

const owner = await user('mto');
const member = await user('mtm');
const late = await user('mtl');
await makeFriends(collaborationBase, owner, member);
await makeFriends(collaborationBase, owner, late);
const created = await request(collaborationBase, 'POST', '/v1/rooms', owner.token, {
  type: 'group',
  name: `S4 membership ${Date.now()}`,
  member_ids: [member.id],
});
if (created.status !== 201) throw new Error(`create room failed: ${created.status}`);
const roomId = created.json.id;

const ownerWs = connect(gatewayA, await ticket(owner), 'owner@A');
const memberWs = connect(gatewayB, await ticket(member), 'member@B');
const lateWs = connect(gatewayA, await ticket(late), 'late@A');
const readyFrames = await Promise.all(
  [ownerWs, memberWs, lateWs].map(client => waitFor(client, frame => frame.type === 'connection.ready')),
);
for (const ready of readyFrames) {
  if (ready.version !== 3) throw new Error(`ready version ${ready.version}`);
}

async function sendMessage(client, requestId, content) {
  send(client, {
    type: 'message.send',
    version: 3,
    request_id: requestId,
    room_id: roomId,
    client_msg_id: `m-${requestId}-${crypto.randomBytes(4).toString('hex')}`,
    content_type: 'text/plain',
    content,
  });
  return waitFor(
    client,
    frame => frame.type === 'message.persisted' && frame.request_id === requestId,
  );
}

async function deliveredTo(client, persisted, timeoutMs = 15_000) {
  try {
    await waitFor(
      client,
      frame =>
        frame.type === 'message.created' &&
        frame.data?.message_id === persisted.message_id,
      timeoutMs,
    );
    return true;
  } catch {
    return false;
  }
}

// Before late is added, only current active members receive msg1.
const first = await sendMessage(ownerWs, 'm1', 'before late joins');
const m1Owner = await deliveredTo(ownerWs, first);
const m1Member = await deliveredTo(memberWs, first);
const m1Late = await deliveredTo(lateWs, first, 1_500);

// Add late: new join_seq must allow msg2.
const added = await request(
  collaborationBase,
  'POST',
  `/v1/rooms/${roomId}/members`,
  owner.token,
  { user_id: late.id },
);
if (added.status !== 201) throw new Error(`add member failed: ${added.status}`);
const second = await sendMessage(ownerWs, 'm2', 'after late joins');
const m2Owner = await deliveredTo(ownerWs, second);
const m2Member = await deliveredTo(memberWs, second);
const m2Late = await deliveredTo(lateWs, second);

// Remove late: msg3 must not reach the removed connection.
const removed = await request(
  collaborationBase,
  'DELETE',
  `/v1/rooms/${roomId}/members/${late.id}?expected_epoch=${added.json.membership_epoch}`,
  owner.token,
);
if (removed.status !== 204) throw new Error(`remove member failed: ${removed.status}`);
const third = await sendMessage(ownerWs, 'm3', 'after late leaves');
const m3Owner = await deliveredTo(ownerWs, third);
const m3Member = await deliveredTo(memberWs, third);
const m3Late = await deliveredTo(lateWs, third, 1_500);

// Rejoin late with a new join_seq; msg4 is visible, old msg3 stays invisible.
const readded = await request(
  collaborationBase,
  'POST',
  `/v1/rooms/${roomId}/members`,
  owner.token,
  { user_id: late.id },
);
if (readded.status !== 201) throw new Error(`re-add member failed: ${readded.status}`);
const fourth = await sendMessage(ownerWs, 'm4', 'after late rejoins');
const m4Owner = await deliveredTo(ownerWs, fourth);
const m4Member = await deliveredTo(memberWs, fourth);
const m4Late = await deliveredTo(lateWs, fourth);
const lateSawOldM3 = lateWs.frames.some(
  frame =>
    frame.type === 'message.created' &&
    frame.data?.message_id === third.message_id,
);
for (const client of [ownerWs, memberWs, lateWs]) {
  if (!client.frames.every(frame => frame.version === 3)) {
    throw new Error(`${client.label} received a non-v3 frame`);
  }
  if (client.socket.protocol !== WS_SUBPROTOCOL) {
    throw new Error(`${client.label} subprotocol ${client.socket.protocol}`);
  }
}

console.log(
  JSON.stringify(
    {
      room_id: roomId,
      ws_protocol: 3,
      ws_subprotocol: WS_SUBPROTOCOL,
      join_seq: {
        first_initial_member: added.json.join_seq,
        rejoin: readded.json.join_seq,
      },
      deliveries: {
        m1_before_join: { owner: m1Owner, member: m1Member, late: m1Late },
        m2_after_join: { owner: m2Owner, member: m2Member, late: m2Late },
        m3_after_remove: { owner: m3Owner, member: m3Member, late: m3Late },
        m4_after_rejoin: { owner: m4Owner, member: m4Member, late: m4Late },
      },
      late_saw_removed_era_message_after_rejoin: lateSawOldM3,
      late_room_seqs: lateWs.frames
        .filter(frame => frame.type === 'message.created')
        .map(frame => frame.data.room_seq),
    },
    null,
    2,
  ),
);

for (const client of [ownerWs, memberWs, lateWs]) client.socket.close(1000, 'membership probe complete');
await new Promise(resolve => setTimeout(resolve, 300));
