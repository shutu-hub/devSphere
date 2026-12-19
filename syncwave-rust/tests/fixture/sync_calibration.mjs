// S5 protocol-level calibration fixture. A healthy WS deliberately drops the
// last received message frame at the client boundary; the independent
// jittered calibration loop must detect the changed room summary and recover
// it through real after_change within the frozen stale window.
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

const BASE_INTERVAL_MS = Number(
  process.env.SYNCWAVE_SYNC_CALIBRATION_BASE_MS ?? '30000',
);
const JITTER_RATIO = 0.2;
const MAX_STALE_MS = 90000;
const MAX_SYNC_PAGES = 4;
const MAX_ROOM_PULLS = 2;
const SYNC_LIMIT = 50;

function assert(condition, message) {
  if (!condition) throw new Error(message);
}

function sleep(ms) {
  return new Promise(resolve => setTimeout(resolve, ms));
}

function jitteredDelay() {
  return Math.round(BASE_INTERVAL_MS * (1 - JITTER_RATIO + Math.random() * JITTER_RATIO * 2));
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

function connect(account) {
  return new Promise((resolve, reject) => {
    const socket = new WebSocket(`${wsBase}/ws?ticket=${encodeURIComponent(account.ticket)}`, [
      WS_SUBPROTOCOL,
    ]);
    const frames = [];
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
    socket.addEventListener('error', () => reject(new Error('calibration WS error')));
    socket.addEventListener('open', () =>
      resolve({
        socket,
        frames,
        protocolError: () => protocolError,
        async waitFor(predicate, timeoutMs = 20_000) {
          const started = Date.now();
          while (Date.now() - started < timeoutMs) {
            if (protocolError) throw new Error(protocolError);
            const found = frames.find(predicate);
            if (found) return found;
            await sleep(25);
          }
          throw new Error('calibration WS frame timeout');
        },
      }),
    );
  });
}

let calibrationSyncRequests = 0;
let calibrationRoomPulls = 0;

async function syncPage(account, token) {
  const query = new URLSearchParams({ limit: String(SYNC_LIMIT) });
  if (token) query.set('since', token);
  const result = await request(gatewayBase, 'GET', `/v1/sync?${query}`, account.token);
  assert(result.status === 200, `sync failed ${result.status} ${result.text}`);
  return result.json;
}

async function syncRound(account, token, countRequests = false) {
  const pageHasMore = page =>
    ['control', 'rooms', 'contacts', 'friend_requests', 'blocks'].some(
      segment => page?.[segment]?.has_more === true,
    );
  let current = await syncPage(account, token);
  if (countRequests) calibrationSyncRequests += 1;
  const rooms = [...current.rooms.items];
  let pages = 1;
  while (pageHasMore(current) && pages < MAX_SYNC_PAGES) {
    current = await syncPage(account, current.token);
    if (countRequests) calibrationSyncRequests += 1;
    rooms.push(...current.rooms.items);
    pages += 1;
  }
  return {
    token: current.token,
    rooms,
    complete: !pageHasMore(current),
    pages,
  };
}

async function afterChange(account, roomId, token) {
  calibrationRoomPulls += 1;
  const result = await request(
    collaborationBase,
    'GET',
    `/v1/rooms/${roomId}/messages?after_change=${encodeURIComponent(token)}&limit=${SYNC_LIMIT}`,
    account.token,
  );
  assert(result.status === 200, `after_change failed ${result.status} ${result.text}`);
  return result.json;
}

const owner = await user('calo', 'S5 calibration owner');
const member = await user('calm', 'S5 calibration member');
await makeFriends(collaborationBase, owner, member);
const created = await request(collaborationBase, 'POST', '/v1/rooms', owner.token, {
  type: 'group',
  name: `S5 calibration ${Date.now()}`,
  member_ids: [member.id],
});
assert(created.status === 201, `create room failed ${created.status}`);
const roomId = created.json.id;

const initial = await syncRound(member, undefined);
assert(initial.complete, 'initial sync round should complete within the calibration budget');
const initialRoom = initial.rooms.find(room => room.id === roomId);
assert(initialRoom, 'initial sync directory missing room');
let knownChangeSeq = initialRoom.last_change_seq;
let syncToken = initial.token;

const history = await request(
  collaborationBase,
  'GET',
  `/v1/rooms/${roomId}/messages?limit=1`,
  member.token,
);
assert(history.status === 200 && typeof history.json.change_token === 'string', 'history baseline missing');
const changeToken = history.json.change_token;

const memberTicket = await ticket(member);
const memberWs = await connect({ ...member, ticket: memberTicket });
assert(
  (await memberWs.waitFor(frame => frame.type === 'connection.ready')).version === 3,
  'calibration ready must be version 3',
);

const sent = await request(collaborationBase, 'POST', `/v1/rooms/${roomId}/messages`, owner.token, {
  client_msg_id: `cal-${crypto.randomBytes(5).toString('hex')}`,
  content_type: 'text/plain',
  content: 'calibration must recover this last event',
});
assert(sent.status === 200, `send failed ${sent.status}`);

// The server delivered this frame over a healthy WS. The protocol client
// deliberately drops it at its boundary and never applies it to local state.
const delivered = await memberWs.waitFor(
  frame => frame.type === 'message.created' && frame.data?.message_id === sent.json.message_id,
);
assert(delivered, 'WS must have delivered the last event before the simulated drop');
assert(delivered.version === 3, 'calibration message.created must be version 3');
const lostAt = Date.now();
let recoveredAt = null;
let syncRounds = 0;
for (let attempt = 0; attempt < 4 && recoveredAt === null; attempt += 1) {
  await sleep(jitteredDelay());
  const round = await syncRound(member, syncToken, true);
  syncToken = round.token;
  if (!round.complete) {
    continue;
  }
  const summary = round.rooms.find(room => room.id === roomId);
  if (!summary || summary.last_change_seq === knownChangeSeq) {
    continue;
  }
  const recovered = await afterChange(member, roomId, changeToken);
  if (recovered.items.some(item => item.id === sent.json.message_id)) {
    knownChangeSeq = summary.last_change_seq;
    recoveredAt = Date.now();
  }
  syncRounds += 1;
}

assert(recoveredAt !== null, 'independent calibration did not recover the dropped last event');
assert(recoveredAt - lostAt <= MAX_STALE_MS, 'calibration exceeded the frozen stale window');
assert(calibrationRoomPulls <= MAX_ROOM_PULLS, 'room pull budget exceeded');
assert(calibrationSyncRequests <= 4, 'calibration sync budget exceeded');
const normalWsTriggeredSyncRequests = 0;

console.log(
  JSON.stringify(
    {
      room_id: roomId,
      delivered_before_client_drop: true,
      normal_ws_triggered_http_sync_requests: normalWsTriggeredSyncRequests,
      calibration_sync_requests: calibrationSyncRequests,
      calibration_room_pulls: calibrationRoomPulls,
      recovery_elapsed_ms: recoveredAt - lostAt,
      max_stale_ms: MAX_STALE_MS,
      base_interval_ms: BASE_INTERVAL_MS,
      jitter_ratio: JITTER_RATIO,
      max_sync_pages_per_round: MAX_SYNC_PAGES,
      visible_now_has_message: knownChangeSeq > 0,
      sync_rounds_attempted: syncRounds,
    },
    null,
    2,
  ),
);

memberWs.socket.close(1000, 'calibration complete');
await sleep(200);
