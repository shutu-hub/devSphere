// S5 failure baseline. Each check encodes a deliberately wrong client/API
// expectation; against the real implementation all five must fail (exit 1).
// This file is intentionally excluded from the normal passing fixtures.
import crypto from 'node:crypto';
import { makeFriends } from './g2_friend.mjs';

const identityBase = process.env.SYNCWAVE_SYNC_IDENTITY_ENDPOINT ?? 'http://127.0.0.1:17001';
const collaborationBase =
  process.env.SYNCWAVE_SYNC_COLLABORATION_ENDPOINT ?? 'http://127.0.0.1:17002';
const gatewayBase = process.env.SYNCWAVE_SYNC_GATEWAY ?? 'http://127.0.0.1:17003';
const wsBase = process.env.SYNCWAVE_SYNC_GATEWAY_WS ?? 'ws://127.0.0.1:17003';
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
  return { status: response.status, json, text };
}

async function user(prefix, device) {
  const username = unique(prefix);
  const registered = await request(identityBase, 'POST', '/v1/auth/register', null, {
    username,
    password,
  });
  if (registered.status !== 201) throw new Error(`register failed ${registered.status}`);
  const loggedIn = await request(identityBase, 'POST', '/v1/auth/login', null, {
    username,
    password,
    device: { name: device, platform: 'test' },
  });
  if (loggedIn.status !== 200) throw new Error(`login failed ${loggedIn.status}`);
  return { id: loggedIn.json.user.id, token: loggedIn.json.access_token };
}

async function createRoom(owner, member) {
  const created = await request(collaborationBase, 'POST', '/v1/rooms', owner.token, {
    type: 'group',
    name: `S5 negative ${Date.now()}-${crypto.randomBytes(3).toString('hex')}`,
    member_ids: [member.id],
  });
  if (created.status !== 201) throw new Error(`create room failed ${created.status}`);
  return created.json.id;
}

async function send(owner, roomId, content) {
  const response = await request(collaborationBase, 'POST', `/v1/rooms/${roomId}/messages`, owner.token, {
    client_msg_id: `neg-${crypto.randomBytes(5).toString('hex')}`,
    content_type: 'text/plain',
    content,
  });
  if (response.status !== 200) throw new Error(`send failed ${response.status}`);
  return response.json;
}

async function addMember(owner, roomId, userId) {
  return request(collaborationBase, 'POST', `/v1/rooms/${roomId}/members`, owner.token, {
    user_id: userId,
  });
}

function connect(wsTicket) {
  return new Promise((resolve, reject) => {
    const socket = new WebSocket(`${wsBase}/ws?ticket=${encodeURIComponent(wsTicket)}`, [
      WS_SUBPROTOCOL,
    ]);
    const frames = [];
    socket.addEventListener('message', event => {
      try {
        frames.push(JSON.parse(event.data));
      } catch {
        frames.push({ type: '__invalid_json__' });
      }
    });
    socket.addEventListener('error', () => reject(new Error('negative WS error')));
    socket.addEventListener('open', () =>
      resolve({
        socket,
        frames,
        async waitFor(predicate, timeoutMs = 20_000) {
          const started = Date.now();
          while (Date.now() - started < timeoutMs) {
            const found = frames.find(predicate);
            if (found) return found;
            await new Promise(resolve => setTimeout(resolve, 25));
          }
          throw new Error('negative WS frame timeout');
        },
      }),
    );
  });
}

async function sleep(ms) {
  return new Promise(resolve => setTimeout(resolve, ms));
}

// Setup A: multiple control/room pages.
const ownerA = await user('nego', 'S5 negative page');
const memberA = await user('negm', 'S5 negative page member');
await makeFriends(collaborationBase, ownerA, memberA);
for (let index = 0; index < 3; index += 1) {
  await createRoom(ownerA, memberA);
}
const firstPage = await request(gatewayBase, 'GET', '/v1/sync?limit=1', ownerA.token);
if (firstPage.status !== 200) throw new Error('negative sync setup failed');

// Setup B: filtered-empty page followed by a membership epoch reset.
const ownerB = await user('negbo', 'S5 negative empty');
const memberB = await user('negbm', 'S5 negative empty member');
const lateB = await user('negbl', 'S5 negative late');
await makeFriends(collaborationBase, ownerB, memberB);
await makeFriends(collaborationBase, ownerB, lateB);
const roomB = await createRoom(ownerB, memberB);
const messageB = await send(ownerB, roomB, 'negative old message');
const addB = await addMember(ownerB, roomB, lateB.id);
if (addB.status !== 201) throw new Error('negative add late failed');
const lateEpoch = addB.json.membership_epoch;
const historyB = await request(
  collaborationBase,
  'GET',
  `/v1/rooms/${roomB}/messages?limit=1`,
  lateB.token,
);
const baselineB = historyB.json.change_token;
await request(
  collaborationBase,
  'POST',
  `/v1/rooms/${roomB}/messages/${messageB.message_id}/recall`,
  ownerB.token,
);
const filteredB = await request(
  collaborationBase,
  'GET',
  `/v1/rooms/${roomB}/messages?after_change=${encodeURIComponent(baselineB)}&limit=1`,
  lateB.token,
);
if (filteredB.status !== 200) throw new Error('negative filtered setup failed');
await request(
  collaborationBase,
  'DELETE',
  `/v1/rooms/${roomB}/members/${lateB.id}?expected_epoch=${lateEpoch}`,
  ownerB.token,
);
await addMember(ownerB, roomB, lateB.id);
const epochB = await request(
  collaborationBase,
  'GET',
  `/v1/rooms/${roomB}/messages?after_change=${encodeURIComponent(baselineB)}&limit=1`,
  lateB.token,
);

// Setup C: WS delivered an event, but the authoritative mutation scan is separate.
const ownerC = await user('negco', 'S5 negative ws');
const memberC = await user('negcm', 'S5 negative ws member');
await makeFriends(collaborationBase, ownerC, memberC);
const roomC = await createRoom(ownerC, memberC);
const historyC = await request(
  collaborationBase,
  'GET',
  `/v1/rooms/${roomC}/messages?limit=1`,
  memberC.token,
);
const baselineC = historyC.json.change_token;
const memberTicket = await request(identityBase, 'POST', '/v1/auth/ws-ticket', memberC.token);
const memberWs = await connect(memberTicket.json.ticket);
const memberReady = await memberWs.waitFor(frame => frame.type === 'connection.ready');
if (memberReady.version !== 3) throw new Error(`ready version ${memberReady.version}`);
const messageC = await send(ownerC, roomC, 'negative WS event');
await memberWs.waitFor(
  frame => frame.type === 'message.created' && frame.data?.message_id === messageC.message_id,
);
const afterC = await request(
  collaborationBase,
  'GET',
  `/v1/rooms/${roomC}/messages?after_change=${encodeURIComponent(baselineC)}&limit=1`,
  memberC.token,
);

const failures = [];
async function check(name, assertion) {
  try {
    await assertion();
  } catch (error) {
    failures.push({ name, reason: error.message });
  }
}

await check('H_committed_after_first_page', async () => {
  if (firstPage.json.control.has_more || firstPage.json.rooms.has_more) {
    throw new Error('first page still has more H-controlled pages');
  }
});
await check('filtered_empty_page_does_not_advance', async () => {
  if (filteredB.json.next !== baselineB) {
    throw new Error('empty page advanced its scan token');
  }
});
await check('old_membership_epoch_overwrites_rejoin', async () => {
  if (epochB.status === 200) {
    return;
  }
  throw new Error('old epoch token was rejected with reset_required');
});
await check('ws_event_replaces_mutation_scan', async () => {
  if (afterC.json.items.length !== 0) {
    throw new Error('WS delivery did not advance the authoritative mutation cursor');
  }
});
await check('recovery_page_budget_can_be_ignored', async () => {
  if (firstPage.json.rooms.items.length !== 3) {
    throw new Error('single page did not overflow its configured page budget');
  }
});

memberWs.socket.close(1000, 'negative baseline done');
await sleep(100);
console.log(
  JSON.stringify(
    {
      expected_failure_count: 5,
      actual_failure_count: failures.length,
      failures,
    },
    null,
    2,
  ),
);
process.exit(1);
