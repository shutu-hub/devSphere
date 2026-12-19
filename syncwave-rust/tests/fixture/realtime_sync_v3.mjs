// G2 real sync v3 / reset / reconnect / WS-v3 fixture.
// Drives real Identity, Collaboration, Realtime Gateway BFF and WebSocket
// against the project's real PostgreSQL/Redis/NATS. No mocks or fabricated
// sync responses. Never prints tokens or the sync-token secret.
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { makeFriends } from './g2_friend.mjs';

const identityBase = process.env.SYNCWAVE_SYNC_IDENTITY_ENDPOINT ?? 'http://127.0.0.1:17001';
const collaborationBase =
  process.env.SYNCWAVE_SYNC_COLLABORATION_ENDPOINT ?? 'http://127.0.0.1:17002';
const gatewayBase = process.env.SYNCWAVE_SYNC_GATEWAY ?? 'http://127.0.0.1:17003';
const gatewayWs = process.env.SYNCWAVE_SYNC_GATEWAY_WS ?? 'ws://127.0.0.1:17003';
const WS_SUBPROTOCOL = 'syncwave.ws.v3';
const password = 'correct horse battery';
const unique = prefix => `${prefix}${crypto.randomBytes(8).toString('hex')}`;
const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../..');
const PG_CONTAINER = 'syncwave-s1-20261215-postgres-1';

function assert(condition, message) {
  if (!condition) throw new Error(message);
}

function envValue(fileName, key) {
  const contents = fs.readFileSync(path.join(repoRoot, 'syncwave-rust', fileName), 'utf8');
  const line = contents
    .split(/\r?\n/)
    .find(candidate => candidate.startsWith(`${key}=`));
  assert(line, `missing local env key ${key} in ${fileName}`);
  return line.slice(key.length + 1);
}

function sql(database, statement) {
  const adminPassword = envValue('.env', 'PG_ADMIN_PASSWORD');
  return execFileSync(
    'wsl',
    [
      '-d',
      'Ubuntu-22.04',
      '--exec',
      'docker',
      'exec',
      '-e',
      `PGPASSWORD=${adminPassword}`,
      PG_CONTAINER,
      'psql',
      '-X',
      '-At',
      '-U',
      'syncwave_fixture_admin',
      '-d',
      database,
      '-c',
      statement,
    ],
    { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] },
  ).trim();
}

async function request(base, method, pathName, token, body) {
  const headers = { Accept: 'application/json' };
  if (body !== undefined) headers['Content-Type'] = 'application/json';
  if (token) headers.Authorization = `Bearer ${token}`;
  const response = await fetch(`${base}${pathName}`, {
    method,
    headers,
    body: body === undefined ? undefined : JSON.stringify(body),
    signal: AbortSignal.timeout(30_000),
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
  return {
    status: response.status,
    json,
    text,
    bytes: Buffer.byteLength(text),
    requestIdHeader: response.headers.get('x-request-id'),
  };
}

async function user(prefix, deviceName) {
  const username = unique(prefix);
  const registered = await request(identityBase, 'POST', '/v1/auth/register', null, {
    username,
    password,
  });
  assert(registered.status === 201, `register failed ${registered.status}`);
  const loggedIn = await request(identityBase, 'POST', '/v1/auth/login', null, {
    username,
    password,
    device: { name: deviceName, platform: 'test' },
  });
  assert(loggedIn.status === 200, `login failed ${loggedIn.status}`);
  return {
    id: loggedIn.json.user.id,
    username,
    token: loggedIn.json.access_token,
  };
}

function sessionIdentity(account) {
  const parts = account.token.split('.');
  assert(parts.length === 3 && parts[0] === 'swa2', 'unexpected access token format');
  const sessionId = parts[1];
  assert(/^[1-9][0-9]{0,18}$/.test(sessionId), 'non-snowflake session id');
  const deviceId = sql(
    'syncwave_identity',
    `SELECT device_id FROM sessions WHERE id = '${sessionId}'`,
  );
  assert(/^[1-9][0-9]{0,18}$/.test(deviceId), 'session device lookup failed');
  return { sessionId, deviceId };
}

function base64url(value) {
  return Buffer.from(value).toString('base64url');
}

// Builds a token with the legacy v2 codec shape, signed with the real sync
// token secret. The v3 codec must reject it as an old version (reset), not as
// an invalid cursor and never treat it as the latest position.
function legacyV2Token(secret, payload) {
  const encoded = base64url(JSON.stringify(payload));
  const signingInput = `v2.${encoded}`;
  const signature = base64url(
    crypto.createHmac('sha256', secret).update(signingInput).digest(),
  );
  return `${signingInput}.${signature}`;
}

function syncPage(account, since, limit) {
  const query = new URLSearchParams({ limit: String(limit) });
  if (since) query.set('since', since);
  return request(gatewayBase, 'GET', `/v1/sync?${query}`, account.token);
}

function segmentHasMore(page) {
  return ['control', 'rooms', 'contacts', 'friend_requests', 'blocks'].some(
    segment => page?.[segment]?.has_more === true,
  );
}

async function collectSync(account, since, limit) {
  let token = since;
  const pages = [];
  for (let calls = 0; calls < 50; calls += 1) {
    const response = await syncPage(account, token, limit);
    assert(
      response.status === 200,
      `sync failed: ${response.status} ${response.json?.error?.code ?? ''}`,
    );
    const page = response.json;
    assert(typeof page?.token === 'string' && page.token.startsWith('v3.'), 'v3 token missing');
    for (const segment of ['control', 'rooms', 'contacts', 'friend_requests', 'blocks']) {
      assert(Array.isArray(page?.[segment]?.items), `missing segment ${segment}`);
      assert(typeof page[segment].has_more === 'boolean', `missing has_more ${segment}`);
    }
    pages.push(page);
    token = page.token;
    if (!segmentHasMore(page)) {
      return { pages, token };
    }
  }
  throw new Error('sync round did not complete within 50 pages');
}

function openSocket(account) {
  return new Promise(async (resolve, reject) => {
    try {
      const issued = await request(identityBase, 'POST', '/v1/auth/ws-ticket', account.token);
      assert(issued.status === 200, `ws ticket failed ${issued.status}`);
      const socket = new WebSocket(
        `${gatewayWs}/ws?ticket=${encodeURIComponent(issued.json.ticket)}`,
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
      socket.addEventListener('error', () => reject(new Error('WebSocket error')));
      socket.addEventListener('open', () =>
        resolve({
          socket,
          frames,
          closed: () => closed,
          protocolError: () => protocolError,
          async waitFor(predicate, timeoutMs = 15_000) {
            const started = Date.now();
            while (Date.now() - started < timeoutMs) {
              if (protocolError) throw new Error(protocolError);
              const found = frames.find(predicate);
              if (found) return found;
              if (closed) throw new Error(`socket closed ${closed.code}`);
              await new Promise(done => setTimeout(done, 25));
            }
            throw new Error('WebSocket frame timeout');
          },
        }),
      );
    } catch (error) {
      reject(error);
    }
  });
}

function signLegacyV2(secret, payload) {
  return legacyV2Token(secret, payload);
}

const secret = envValue('collaboration.local.env', 'SYNCWAVE_SYNC_TOKEN_SECRET');
const owner = await user('v3own', 'G2 sync v3 owner');
const member = await user('v3mem', 'G2 sync v3 member');
const pendingA = await user('v3pa', 'G2 sync v3 pending A');
const pendingB = await user('v3pb', 'G2 sync v3 pending B');
const blocked = await user('v3blk', 'G2 sync v3 blocked');

await makeFriends(collaborationBase, owner, member);
const remark = '好友备注';
const remarkSet = await request(
  collaborationBase,
  'PATCH',
  `/v1/contacts/${member.id}`,
  owner.token,
  { remark },
);
assert(remarkSet.status === 200, `set remark failed ${remarkSet.status}`);

const requestA = await request(collaborationBase, 'POST', '/v1/contacts/requests', pendingA.token, {
  target_id: owner.id,
  message: 'pending A',
});
assert(requestA.status === 201, `pending A request failed ${requestA.status}`);
const requestB = await request(collaborationBase, 'POST', '/v1/contacts/requests', pendingB.token, {
  target_id: owner.id,
  message: 'pending B',
});
assert(requestB.status === 201, `pending B request failed ${requestB.status}`);
const requestAId = requestA.json.request.id;
const requestBId = requestB.json.request.id;
assert(requestAId && requestBId && requestAId !== requestBId, 'distinct pending ids');

const block = await request(
  collaborationBase,
  'PUT',
  `/v1/contacts/blocks/${blocked.id}`,
  owner.token,
);
assert(block.status === 204, `block failed ${block.status}`);

const groupName = `G2 sync v3 ${Date.now()}`;
const created = await request(collaborationBase, 'POST', '/v1/rooms', owner.token, {
  type: 'group',
  name: groupName,
  member_ids: [member.id],
});
assert(created.status === 201, `group create failed ${created.status}`);
const roomId = created.json.id;

// v3 first round with limit=1: every segment is present and paged. The second
// pending request makes friend_requests.has_more true on the first page.
const first = await syncPage(owner, undefined, 1);
assert(first.status === 200, `initial v3 sync failed ${first.status}`);
const firstPage = first.json;
assert(typeof firstPage.token === 'string' && firstPage.token.startsWith('v3.'), 'v3 token expected');
for (const segment of ['token', 'control', 'rooms', 'contacts', 'friend_requests', 'blocks']) {
  assert(segment in firstPage, `missing v3 top-level ${segment}`);
}
assert(Array.isArray(firstPage.contacts.items) && firstPage.contacts.items.length === 1, 'contacts page');
assert(firstPage.contacts.has_more === false, 'one contact fits limit=1');
assert(firstPage.contacts.items[0].user_id === member.id, 'contact user id');
assert(firstPage.contacts.items[0].remark === remark, 'contact remark passthrough');
assert(typeof firstPage.contacts.items[0].created_at === 'string', 'contact created_at');
assert(firstPage.blocks.items.length === 1 && firstPage.blocks.items[0].user_id === blocked.id, 'block page');
assert(Array.isArray(firstPage.friend_requests.items), 'friend_requests page');
assert(firstPage.friend_requests.items.length === 1, 'limit=1 pending page size');
assert(firstPage.friend_requests.has_more === true, 'second pending request must remain');
const pendingItem = firstPage.friend_requests.items[0];
assert(
  pendingItem.id === requestAId || pendingItem.id === requestBId,
  'pending item id',
);
assert(pendingItem.status === 'pending', 'pending status');
assert(pendingItem.target_id === owner.id, 'pending target');
assert(
  pendingItem.requester_id === pendingA.id || pendingItem.requester_id === pendingB.id,
  'pending requester',
);
assert(typeof pendingItem.message === 'string' && typeof pendingItem.created_at === 'string', 'pending fields');
assert(!('resolved_at' in pendingItem), 'pending item must not expose resolved_at');
assert(firstPage.rooms.items.length === 1 && firstPage.rooms.items[0].id === roomId, 'room directory');
const roomSummary = firstPage.rooms.items[0];
assert(roomSummary.status === 'active', 'room status');
assert(roomSummary.profile_version >= 1 && typeof roomSummary.mute_all === 'boolean', 'room G2 fields');
assert(roomSummary.membership?.role === 'owner', 'owner membership role');
assert('acl_version' in roomSummary, 'room summary acl_version');

const second = await syncPage(owner, firstPage.token, 1);
assert(second.status === 200, `second v3 sync page failed ${second.status}`);
assert(second.json.token !== firstPage.token, 'v3 token must advance');
const secondPending = second.json.friend_requests.items;
assert(secondPending.length === 1 && secondPending[0].id !== pendingItem.id, 'second pending page');
const pendingIds = [pendingItem.id, secondPending[0].id].sort();
assert(
  JSON.stringify(pendingIds) === JSON.stringify([requestAId, requestBId].sort()),
  'both pending requests enumerated once',
);
assert(second.json.friend_requests.has_more === false, 'pending page complete');
const completedToken = second.json.token;
assert(!segmentHasMore(second.json), 'round complete');

// Old v2 sync token through the real BFF must be an explicit reset, not 200,
// 503 or an empty "latest" page.
const identity = sessionIdentity(owner);
const legacySyncPayload = {
  kind: 'sync',
  v: 2,
  uid: owner.id,
  did: identity.deviceId,
  sid: identity.sessionId,
  upper: 0,
  control_seq: 0,
  control_done: false,
  dir_after: null,
  dir_done: false,
};
const legacySyncToken = signLegacyV2(secret, legacySyncPayload);
const legacySync = await syncPage(owner, legacySyncToken, 50);
assert(legacySync.status === 409, `v2 sync token must be 409 reset_required, got ${legacySync.status}`);
assert(legacySync.json?.error?.code === 'reset_required', 'v2 sync token error code');
assert(legacySync.json?.error?.reset_scope === 'sync', 'v2 sync token reset scope');
assert(legacySync.json?.token === undefined, 'reset must not return a new token');
assert(legacySync.json?.rooms === undefined, 'reset must not return a fake empty page');
assert(/^[0-9a-f]{32}$/.test(legacySync.json?.error?.request_id ?? ''), 'reset request_id');
assert(legacySync.requestIdHeader === legacySync.json.error.request_id, 'x-request-id matches error');

// Shared v2 room after_change token must reset with room scope directly from
// Collaboration; current history/after_change tokens are v3.
const history = await request(
  collaborationBase,
  'GET',
  `/v1/rooms/${roomId}/messages?limit=1`,
  owner.token,
);
assert(history.status === 200, `history failed ${history.status}`);
assert(history.json.change_token?.startsWith('v3.'), 'room change token must be v3');
const legacyRoomToken = signLegacyV2(secret, {
  kind: 'room',
  v: 2,
  uid: owner.id,
  did: identity.deviceId,
  sid: identity.sessionId,
  room_id: roomId,
  membership_epoch: 1,
  upper: 0,
  scan_seq: 0,
});
const legacyRoom = await request(
  collaborationBase,
  'GET',
  `/v1/rooms/${roomId}/messages?after_change=${encodeURIComponent(legacyRoomToken)}&limit=1`,
  owner.token,
);
assert(legacyRoom.status === 409, `v2 room token must be 409, got ${legacyRoom.status}`);
assert(legacyRoom.json?.error?.code === 'reset_required', 'v2 room token error code');
assert(legacyRoom.json?.error?.reset_scope === 'room', 'v2 room token reset scope');
const currentAfterChange = await request(
  collaborationBase,
  'GET',
  `/v1/rooms/${roomId}/messages?after_change=${encodeURIComponent(history.json.change_token)}&limit=1`,
  owner.token,
);
assert(currentAfterChange.status === 200, `v3 room change token failed ${currentAfterChange.status}`);

// WS protocol is v3 with no contact/group frames. A real contact change and
// a real group creation must not push any new G2 frame to a connected client.
const socket = await openSocket(owner);
const ready = await socket.waitFor(frame => frame.type === 'connection.ready');
assert(ready.version === 3, `WS protocol must be v3, got ${ready.version}`);
assert(socket.socket.protocol === WS_SUBPROTOCOL, `subprotocol ${socket.socket.protocol}`);
const accepted = await request(
  collaborationBase,
  'POST',
  `/v1/contacts/requests/${requestAId}/accept`,
  owner.token,
);
assert(accepted.status === 200, `accept pending failed ${accepted.status}`);
await new Promise(done => setTimeout(done, 800));
const forbiddenFrames = new Set([
  'contact.updated',
  'contact.created',
  'contact.deleted',
  'friend_request.created',
  'friend_request.updated',
  'block.updated',
  'block.created',
  'room.member.changed',
  'room.member.updated',
  'room.created',
  'room.updated',
  'room.disbanded',
  'room.muted',
]);
const unexpected = socket.frames.filter(frame => forbiddenFrames.has(frame.type));
assert(unexpected.length === 0, `G2 must not add WS frames, saw ${unexpected.map(frame => frame.type).join(',')}`);
assert(
  socket.frames.every(frame => frame.version === 3),
  'all server frames must be version 3',
);

// v3 client send/read still works over real WS -> Collaboration -> Outbox ->
// Router -> Gateway.
const sendRequestId = `v3-ws-${crypto.randomBytes(4).toString('hex')}`;
const clientMsgId = `v3-ws-${crypto.randomBytes(8).toString('hex')}`;
socket.socket.send(
  JSON.stringify({
    type: 'message.send',
    version: 3,
    request_id: sendRequestId,
    room_id: roomId,
    client_msg_id: clientMsgId,
    content_type: 'text/plain',
    content: 'G2 ws v3 unchanged',
  }),
);
const persisted = await socket.waitFor(
  frame => frame.type === 'message.persisted' && frame.request_id === sendRequestId,
);
assert(persisted.version === 3, 'persisted frame version');
const createdFrame = await socket.waitFor(
  frame => frame.type === 'message.created' && frame.data?.message_id === persisted.message_id,
);
assert(createdFrame.version === 3, 'message.created frame version');
assert(
  !socket.frames.some(frame => forbiddenFrames.has(frame.type)),
  'no G2-specific frames during message flow',
);

// Unknown G2 client frame types must still close 1008 (no silent new frame).
const badSocket = await openSocket(owner);
await badSocket.waitFor(frame => frame.type === 'connection.ready');
badSocket.socket.send(JSON.stringify({ type: 'contact.updated', version: 3 }));
const badClosed = await new Promise((resolve, reject) => {
  const started = Date.now();
  const timer = setInterval(() => {
    if (badSocket.closed()) {
      clearInterval(timer);
      resolve(badSocket.closed());
    } else if (Date.now() - started > 5_000) {
      clearInterval(timer);
      reject(new Error('unknown G2 client frame did not close 1008'));
    }
  }, 25);
});
assert(badClosed.code === 1008, `unknown G2 client frame close code ${badClosed.code}`);

// Reconnect: after contact accept, a fresh WS reconnects and a v3 sync round
// started from the previously completed token converges the complete sets.
socket.socket.close(1000, 'G2 sync v3 reconnect');
await new Promise(done => setTimeout(done, 200));
const reconnected = await openSocket(owner);
const readyAgain = await reconnected.waitFor(frame => frame.type === 'connection.ready');
assert(readyAgain.version === 3, 'reconnected WS must be v3');
const collected = await collectSync(owner, completedToken, 1);
const contacts = collected.pages.flatMap(page => page.contacts.items);
const pendingAfter = collected.pages.flatMap(page => page.friend_requests.items);
const contactIds = contacts.map(item => item.user_id).sort();
assert(
  JSON.stringify(contactIds) === JSON.stringify([member.id, pendingA.id].sort()),
  'accepted friend must appear as a complete contact set after reconnect',
);
assert(
  pendingAfter.length === 1 && pendingAfter[0].id === requestBId,
  'accepted request must leave the pending set; only pending B remains',
);
const blocksAfter = collected.pages.flatMap(page => page.blocks.items);
assert(blocksAfter.length === 1 && blocksAfter[0].user_id === blocked.id, 'block set preserved');

// A rejected/expired legacy token is never accepted as the latest cursor.
const badLegacy = await syncPage(owner, 'v2.not-a-token', 1);
assert(badLegacy.status === 409, 'any v2 legacy prefix must reset');

console.log(
  JSON.stringify(
    {
      room_id: roomId,
      v3_segments: {
        contacts: true,
        friend_requests: true,
        blocks: true,
        paged_friend_requests: true,
      },
      legacy_v2_sync_reset: {
        status: legacySync.status,
        code: legacySync.json.error.code,
        reset_scope: legacySync.json.error.reset_scope,
        token_absent: legacySync.json.token === undefined,
      },
      legacy_v2_room_reset: {
        status: legacyRoom.status,
        code: legacyRoom.json.error.code,
        reset_scope: legacyRoom.json.error.reset_scope,
      },
      current_v3_room_change_token: true,
      ws_protocol: 3,
      ws_subprotocol: WS_SUBPROTOCOL,
      ws_no_g2_frames: true,
      ws_unknown_g2_frame_close: badClosed.code,
      reconnect_contacts_converged: true,
      reconnect_pending_remaining: pendingAfter.length,
    },
    null,
    2,
  ),
);
reconnected.socket.close(1000, 'G2 sync v3 complete');
await new Promise(done => setTimeout(done, 200));
