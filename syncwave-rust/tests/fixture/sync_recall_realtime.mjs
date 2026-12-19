// S5 real early-recall path through Outbox → JetStream → Router → Gateway WS.
import crypto from 'node:crypto';
import { makeFriends } from './g2_friend.mjs';

const identityBase = process.env.SYNCWAVE_SYNC_IDENTITY_ENDPOINT ?? 'http://127.0.0.1:17001';
const collaborationBase =
  process.env.SYNCWAVE_SYNC_COLLABORATION_ENDPOINT ?? 'http://127.0.0.1:17002';
const gateway = process.env.SYNCWAVE_SYNC_GATEWAY ?? 'ws://127.0.0.1:17003';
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

async function user(prefix, device) {
  const username = unique(prefix);
  const registered = await request(identityBase, 'POST', '/v1/auth/register', null, {
    username,
    password,
  });
  assert(registered.status === 201, `register failed ${registered.status}`);
  const loggedIn = await request(identityBase, 'POST', '/v1/auth/login', null, {
    username,
    password,
    device: { name: device, platform: 'test' },
  });
  assert(loggedIn.status === 200, `login failed ${loggedIn.status}`);
  return { id: loggedIn.json.user.id, token: loggedIn.json.access_token };
}

async function ticket(account) {
  const issued = await request(identityBase, 'POST', '/v1/auth/ws-ticket', account.token);
  assert(issued.status === 200, `ticket failed ${issued.status}`);
  return issued.json.ticket;
}

function connect(label, wsTicket) {
  return new Promise((resolve, reject) => {
    const socket = new WebSocket(`${gateway}/ws?ticket=${encodeURIComponent(wsTicket)}`, [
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
    socket.addEventListener('error', () => reject(new Error(`${label} WebSocket error`)));
    socket.addEventListener('open', () =>
      resolve({
        label,
        socket,
        frames,
        closed: () => closed,
        protocolError: () => protocolError,
        async waitFor(predicate, timeoutMs = 20_000) {
          const started = Date.now();
          while (Date.now() - started < timeoutMs) {
            if (protocolError) throw new Error(`${label}: ${protocolError}`);
            const found = frames.find(predicate);
            if (found) return found;
            if (closed) throw new Error(`${label} closed ${closed.code} ${closed.reason}`);
            await new Promise(resolve => setTimeout(resolve, 25));
          }
          throw new Error(`${label} timed out waiting for frame`);
        },
      }),
    );
  });
}

const owner = await user('rco', 'S5 recall owner');
const member = await user('rcm', 'S5 recall member');
const latecomer = await user('rcl', 'S5 recall latecomer');
await makeFriends(collaborationBase, owner, member);
await makeFriends(collaborationBase, owner, latecomer);
const created = await request(collaborationBase, 'POST', '/v1/rooms', owner.token, {
  type: 'group',
  name: `S5 recall ${Date.now()}`,
  member_ids: [member.id],
});
assert(created.status === 201, `create room failed ${created.status}`);
const roomId = created.json.id;

const memberWs = await connect('member', await ticket(member));
assert(
  (await memberWs.waitFor(frame => frame.type === 'connection.ready')).version === 3,
  'member ready must be version 3',
);

const sent = await request(collaborationBase, 'POST', `/v1/rooms/${roomId}/messages`, owner.token, {
  client_msg_id: `recall-${crypto.randomBytes(6).toString('hex')}`,
  content_type: 'text/plain',
  content: 'S5 realtime recall content',
});
assert(sent.status === 200, `send failed ${sent.status}`);
await memberWs.waitFor(
  frame => frame.type === 'message.created' && frame.data?.message_id === sent.json.message_id,
);

const added = await request(
  collaborationBase,
  'POST',
  `/v1/rooms/${roomId}/members`,
  owner.token,
  { user_id: latecomer.id },
);
assert(added.status === 201, `add latecomer failed ${added.status} ${added.text}`);
const latecomerWs = await connect('latecomer', await ticket(latecomer));
assert(
  (await latecomerWs.waitFor(frame => frame.type === 'connection.ready')).version === 3,
  'latecomer ready must be version 3',
);

const recalled = await request(
  collaborationBase,
  'POST',
  `/v1/rooms/${roomId}/messages/${sent.json.message_id}/recall`,
  owner.token,
);
assert(recalled.status === 200, `recall failed ${recalled.status}`);

const updated = await memberWs.waitFor(
  frame =>
    frame.type === 'message.updated' &&
    frame.data?.message_id === sent.json.message_id &&
    frame.data?.message_version === 2,
);
assert(!('content' in updated.data), 'message.updated WS frame must not carry content');
assert(updated.data.recalled_by === owner.id, 'message.updated must carry recalled_by');
assert(updated.data.room_seq === sent.json.room_seq, 'message.updated must carry original room_seq');
assert(
  memberWs.frames.every(frame => frame.version === 3),
  'all received WS frames must be protocol v3',
);

await new Promise(resolve => setTimeout(resolve, 700));
assert(
  !latecomerWs.frames.some(frame => frame.type === 'message.updated'),
  'latecomer must not receive recalled pre-join message',
);

console.log(
  JSON.stringify(
    {
      room_id: roomId,
      message_id: sent.json.message_id,
      member_received_message_updated: true,
      latecomer_received_message_updated: false,
      frame_has_content: false,
      original_room_seq_preserved: updated.data.room_seq,
    },
    null,
    2,
  ),
);
memberWs.socket.close(1000, 'done');
latecomerWs.socket.close(1000, 'done');
await new Promise(resolve => setTimeout(resolve, 200));
